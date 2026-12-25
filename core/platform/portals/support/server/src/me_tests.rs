//! Help in the customer apps: a customer signs in with their phone, reads, writes, is answered and asks for a call;
//! another customer sees none of it.

use crate::tests::{ORG, World, world_with};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use dashapp_sdui::testing::{Link, follow, pressed, submit, words};
use portal_engine::customer::{HEADER, fingerprint};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const IDA: &str = "ida-key-ida-key-ida-key-ida-key-ida-key-ida-key";
const BEN: &str = "ben-key-ben-key-ben-key-ben-key-ben-key-ben-key";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";

impl World {
    async fn signs_in(&self, key: &str, name: &str, phone: &str) {
        let v = json!({ "customer": name, "name": name, "phone": phone, "app": "shop", "keyHash": fingerprint(key),
            "until": "2099-01-01T00:00:00.000Z", "status": "active" });
        let data = json!({ "id": name, "title": name, "values": v, "source": null });
        let ev = Envelope::new("customers.sign-ins.created", "customers", ORG, "x", 1, data);
        self.h.send(ev).await;
    }

    async fn me(
        &self,
        key: &str,
        (method, url, body): (String, String, Value),
    ) -> (StatusCode, Value) {
        let method: Method = method.parse().unwrap();
        self.h
            .call_with(method, &url, Some(body), None, &[(HEADER, key)])
            .await
    }

    async fn reads(&self, key: &str, path: &str) -> (StatusCode, Value) {
        let url = format!("/api/public/support/{ORG}/me/{path}");
        self.me(key, ("GET".into(), url, json!({}))).await
    }

    async fn shows(&self, key: &str, route: &str) -> Value {
        let (s, v) = self.reads(key, &format!("screens/{route}")).await;
        assert_eq!(s, StatusCode::OK, "{route}: {v}");
        v
    }

    async fn photo(&self, key: &str, part: &str, bytes: &[u8]) -> (StatusCode, Value) {
        let mut body = format!(
            "--b\r\nContent-Disposition: form-data; name=\"{part}\"; filename=\"my.png\"\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n--b--\r\n");
        let headers = [
            (HEADER, key),
            ("content-type", "multipart/form-data; boundary=b"),
        ];
        let url = format!("/api/public/support/{ORG}/me/photo");
        let sent = self
            .h
            .with_headers(Method::POST, &url, Body::from(body), &headers);
        let (s, bytes) = sent.await;
        (s, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    /// A ticket of Ida's, sent as her app sends it: its id.
    async fn asks(&self, subject: &str, photo: Value) -> String {
        let form = self.shows(IDA, "help/new").await;
        let typed = json!({ "ticket.subject": subject, "ticket.message": "The box was empty.", "ticket.photo": photo });
        let (s, made) = self.me(IDA, submit(&form, "Send", &typed)).await;
        assert_eq!(s, StatusCode::OK, "{made}");
        made["id"].as_str().unwrap().to_owned()
    }
}

async fn helped() -> World {
    let w = world_with(false).await;
    w.settings(json!({ "publicHelp": true, "utcOffsetMinutes": 330 }))
        .await;
    w.signs_in(IDA, "Ida", "9876543210").await;
    w.signs_in(BEN, "Ben", "+919000000001").await;
    w
}

#[tokio::test(flavor = "multi_thread")]
async fn a_problem_is_told_answered_and_rated_in_the_app() {
    let w = helped().await;
    let (s, kept) = w.photo(IDA, "file", PNG).await;
    assert_eq!(
        (s, &kept["mime"]),
        (StatusCode::OK, &json!("image/png")),
        "{kept}"
    );
    let id = w.asks("Empty box", kept.clone()).await;
    let ticket = &w.all("tickets").await[0]["values"];
    assert_eq!(ticket["channel"], "app");
    assert_eq!(ticket["customer"], "Ida");
    assert_eq!(ticket["phone"], "9876543210");
    assert_eq!(ticket["attachments"].as_array().unwrap().len(), 1);

    // The team answers, with a note the customer must not see.
    let to = format!("/tickets/{id}/replies");
    for body in [
        json!({ "body": "A new one is on its way.\n\nSorry!" }),
        json!({ "body": "Third time this week", "role": "note" }),
    ] {
        let (s, said) = w.post(&to, body).await;
        assert!(s.is_success(), "{said}");
    }
    let home = w.shows(IDA, "help").await;
    assert!(
        words(&home).contains("Empty box") && words(&home).contains("Answered"),
        "{home}"
    );
    let screen = w.shows(IDA, &format!("help/ticket/{id}")).await;
    let read = words(&screen);
    assert!(
        read.contains("A new one is on its way.") && read.contains("Sorry!"),
        "{read}"
    );
    assert!(
        read.contains("The box was empty.") && read.contains("1 picture or file"),
        "{read}"
    );
    for hidden in ["agent@acme.com", "Third time this week"] {
        assert!(!read.contains(hidden), "{read}");
    }

    // Ida answers with words, then with a picture alone; an empty answer is refused.
    let say = submit(&screen, "Send", &json!({ "say.body": "Thank you" }));
    assert_eq!(w.me(IDA, say).await.0, StatusCode::OK);
    let (_, kept) = w.photo(IDA, "file", PNG).await;
    let say = submit(&screen, "Send", &json!({ "say.photo": kept }));
    assert_eq!(w.me(IDA, say).await.0, StatusCode::OK);
    let nothing = submit(&screen, "Send", &json!({}));
    let (s, wrong) = w.me(IDA, nothing).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    assert!(words(&w.shows(IDA, "help").await).contains("We are on it"));

    // Solved: she rates it, once, and may still write.
    let solved = Some(json!({ "status": "resolved" }));
    let (s, said) = w
        .call(
            &w.agent,
            Method::POST,
            &format!("/tickets/{id}/status"),
            solved,
        )
        .await;
    assert!(s.is_success(), "{said}");
    let screen = w.shows(IDA, &format!("help/ticket/{id}")).await;
    let rate = submit(&screen, "4 ★", &json!({ "say.comment": "Quick" }));
    let (s, said) = w.me(IDA, rate).await;
    assert_eq!(s, StatusCode::OK, "{said}");
    let ticket = &w.all("tickets").await[0]["values"];
    assert_eq!(
        (&ticket["rating"], &ticket["feedback"]),
        (&json!(4), &json!("Quick"))
    );
    let screen = w.shows(IDA, &format!("help/ticket/{id}")).await;
    assert!(words(&screen).contains("You rated our help 4 of 5."));
    assert!(!pressed(&screen, "Send").is_empty());

    // Closed for longer than Settings lets her open it again.
    w.settings(json!({ "reopenDays": 0 })).await;
    let old = json!({ "subject": "Old", "customer": "Ida", "phone": "+91 98765-43210", "category": "question", "priority": "low",
        "channel": "phone", "status": "closed", "resolvedAt": "2020-01-01T00:00:00.000Z" });
    let old = w.seed("tickets", old).await;
    let screen = w.shows(IDA, &format!("help/ticket/{old}")).await;
    assert!(
        words(&screen).contains("This ticket is closed."),
        "{screen}"
    );
    let url = format!("/api/public/support/{ORG}/me/tickets/{old}/replies");
    let (s, _) = w
        .me(IDA, ("POST".into(), url, json!({ "body": "Hello?" })))
        .await;
    assert!(s.is_client_error());
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_reads_or_changes_the_tickets_of_another_phone() {
    let w = helped().await;
    let id = w.asks("My secret", json!("")).await;
    // Typed by the team without a phone, or with a phone that is too short: nobody's.
    for phone in ["", "87654321"] {
        let mut v = crate::tests::new_ticket();
        v["phone"] = json!(phone);
        v["status"] = json!("open");
        let id = w.seed("tickets", v).await;
        let (s, _) = w.reads(IDA, &format!("screens/help/ticket/{id}")).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
    assert!(!words(&w.shows(IDA, "help").await).contains("Refund not received"));
    assert!(!words(&w.shows(BEN, "help").await).contains("My secret"));
    let (s, _) = w.reads(BEN, &format!("screens/help/ticket/{id}")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for (to, body) in [
        ("replies", json!({ "body": "It is me, Ida" })),
        ("rating", json!({ "rating": 1 })),
    ] {
        let url = format!("/api/public/support/{ORG}/me/tickets/{id}/{to}");
        let (s, _) = w.me(BEN, ("POST".into(), url, body)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{to}");
    }
    assert_eq!(w.all("ticket-replies").await.len(), 1);
    // A phone too short to tell somebody by, no key, and another organization.
    let short = "short-key-short-key-short-key-short-key-short-key";
    w.signs_in(short, "Sam", "3210").await;
    assert_eq!(
        w.reads(short, "screens/help").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.reads("", "screens/help").await.0,
        StatusCode::UNAUTHORIZED
    );
    let other = "/api/public/support/other/me/screens/help".to_owned();
    assert_eq!(
        w.me(IDA, ("GET".into(), other, json!({}))).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.reads(IDA, "screens/tickets").await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_back_is_asked_for_once() {
    let w = helped().await;
    let form = w.shows(IDA, "help/call").await;
    let url = format!("/api/public/support/{ORG}/me/calls");
    let late = json!({ "reason": "Bill", "when": "2020-01-01T10:00:00.000Z" });
    let (s, said) = w.me(IDA, ("POST".into(), url, late)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{said}");
    let ask = submit(
        &form,
        "Ask for a call",
        &json!({ "call.reason": "About my bill" }),
    );
    let (s, said) = w.me(IDA, ask.clone()).await;
    assert_eq!(s, StatusCode::OK, "{said}");
    assert!(said["reference"].is_string(), "{said}");
    assert!(w.me(IDA, ask).await.0.is_client_error());
    let calls = w.all("callbacks").await;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["values"]["phone"], "9876543210");
    for route in ["help", "help/call"] {
        let shown = words(&w.shows(IDA, route).await);
        assert!(
            shown.contains("We will call you on 9876543210 as soon as we can."),
            "{shown}"
        );
    }
    assert!(!words(&w.shows(BEN, "help").await).contains("We will call you"));

    // Ben asks for a time that is offered; it is said back to him.
    let form = w.shows(BEN, "help/call").await;
    let times = crate::me::call_times(crate::rules::now_ms(), 330);
    let (at, label) = &times[times.len() - 1];
    let ask = submit(
        &form,
        "Ask for a call",
        &json!({ "call.reason": "Hours", "call.when": at }),
    );
    let (s, said) = w.me(BEN, ask).await;
    assert_eq!(s, StatusCode::OK, "{said}");
    let shown = words(&w.shows(BEN, "help").await);
    assert!(
        shown.contains("We will call you on +919000000001, "),
        "{shown} {label}"
    );

    // Calls that were made are listed under the form.
    let done = json!({ "name": "Cy", "phone": "9111111111", "reason": "x", "status": "closed", "requestNo": "CB-77" });
    w.seed("callbacks", done).await;
    let cy = "cy-key-cy-key-cy-key-cy-key-cy-key-cy-key-cy-key";
    w.signs_in(cy, "Cy", "9111111111").await;
    assert!(words(&w.shows(cy, "help/call").await).contains("CB-77"));
}

#[tokio::test(flavor = "multi_thread")]
async fn questions_are_searched_and_every_link_opens() {
    let w = helped().await;
    let faq = |q: &str, active: bool| json!({ "question": q, "answer": "Within 5 days.\n\nTo your card.", "category": "billing", "active": active });
    let refund = w.seed("faqs", faq("When does a refund come?", true)).await;
    let hidden = w.seed("faqs", faq("Hidden refund rule", false)).await;
    let (s, page) = w.reads(IDA, "questions?q=refund&category=billing").await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 1, "{page}");
    assert_eq!(w.reads(IDA, "questions?category=other").await.1["total"], 0);
    let answer = w.shows(IDA, &format!("help/question/{refund}")).await;
    assert!(words(&answer).contains("To your card."));
    let (s, _) = w
        .reads(IDA, &format!("screens/help/question/{hidden}"))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    w.asks("A question", json!("")).await;
    let seen = follow(
        &["help"],
        |_| false,
        async |link: &Link| match link {
            Link::Screen(route) => w.shows(IDA, route).await,
            Link::List(url) => {
                let (s, page) = w.me(IDA, ("GET".into(), url.clone(), json!({}))).await;
                assert_eq!(s, StatusCode::OK, "{url}: {page}");
                page
            }
        },
    )
    .await;
    assert_eq!(seen.len(), 6, "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_decide_what_help_is_there() {
    let w = helped().await;
    // No pictures: no camera, and none is taken.
    w.settings(json!({ "problemScreenshots": false })).await;
    assert!(!words(&w.shows(IDA, "help/new").await).contains("\"capture\""));
    assert_eq!(w.photo(IDA, "file", PNG).await.0, StatusCode::NOT_FOUND);
    w.settings(json!({ "problemScreenshots": true })).await;
    assert_eq!(w.photo(IDA, "other", PNG).await.0, StatusCode::BAD_REQUEST);
    assert!(w.photo(IDA, "file", b"#!/bin/sh").await.0.is_client_error());
    let big = vec![0; 10 * 1024 * 1024 + 1];
    assert!(w.photo(IDA, "file", &big).await.0.is_client_error());

    // A mistake in the form keeps the picture; the eleventh ticket in an hour is refused.
    let (_, kept) = w.photo(IDA, "file", PNG).await;
    let url = format!("/api/public/support/{ORG}/me/tickets");
    let ticket =
        |subject: &str| json!({ "subject": subject, "message": "Help", "photo": kept.clone() });
    let send = |body: Value| w.me(IDA, ("POST".into(), url.clone(), body));
    assert_eq!(send(ticket("")).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(send(ticket("One")).await.0, StatusCode::OK);
    let plain = json!({ "subject": "More", "message": "Help" });
    for _ in 0..9 {
        assert_eq!(send(plain.clone()).await.0, StatusCode::OK);
    }
    assert!(send(plain.clone()).await.0.is_client_error());

    // The help page is closed: the app says so, and nothing is taken.
    w.settings(json!({ "publicHelp": false })).await;
    let shown = w.shows(IDA, "help").await;
    assert!(
        words(&shown).contains("Please ask Acme directly."),
        "{shown}"
    );
    assert_eq!(
        w.reads(IDA, "screens/help/new").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.reads(IDA, "questions").await.0, StatusCode::NOT_FOUND);
    assert_eq!(send(plain).await.0, StatusCode::NOT_FOUND);
}
