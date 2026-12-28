//! The Uploads API end to end against MongoDB (`TEST_MONGODB_URI`): the library and who sees what, uploads in parts
//! and the rules, upload links from outside, imports, the other portals' files, the storage figures and the MCP tools.

use crate::Uploads;
use crate::import::Importer;
use crate::store::PART;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Redirect;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::config::portal_url;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const DEFINITION: &str = include_str!("../../portal.json");
const ORG: &str = "acme";

struct World {
    h: Harness,
    owner: String,
    max: String,
    mia: String,
}

/// A PNG as far as its first bytes tell: `w` × `h` pixels, `size` bytes.
fn png(w: u32, h: u32, size: usize) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.resize(size.max(b.len()), 7);
    b
}

impl World {
    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(
                method,
                &format!("/api/o/{ORG}/library{path}"),
                body,
                Some(who),
            )
            .await
    }

    async fn get(&self, who: &str, path: &str) -> Value {
        let (s, v) = self.call(who, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        v
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::POST, path, Some(body)).await
    }

    /// A call that must work; its answer.
    async fn ok(&self, who: &str, method: Method, path: &str, body: Value) -> Value {
        let (s, v) = self.call(who, method, path, Some(body)).await;
        assert!(s.is_success(), "{path}: {s} {v}");
        v
    }

    async fn part(&self, who: &str, id: &str, n: usize, bytes: &[u8]) -> StatusCode {
        self.h
            .raw(
                Method::PUT,
                &format!("/api/o/{ORG}/library/uploads/{id}/parts/{n}"),
                Body::from(bytes.to_vec()),
                Some("application/octet-stream"),
                Some(who),
            )
            .await
            .status()
    }

    /// Sends a file as the browser does: start, every part, finish.
    async fn send(&self, who: &str, name: &str, bytes: &[u8], more: Value) -> (StatusCode, Value) {
        let mut body = json!({ "name": name, "size": bytes.len() });
        for (k, v) in more.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (s, started) = self.post(who, "/uploads", body).await;
        if s != StatusCode::CREATED {
            return (s, started);
        }
        let id = started["id"].as_str().unwrap();
        assert_eq!(started["partSize"], PART);
        for (n, p) in bytes.chunks(PART).enumerate() {
            assert_eq!(self.part(who, id, n, p).await, StatusCode::NO_CONTENT);
        }
        self.post(who, &format!("/uploads/{id}/finish"), json!({}))
            .await
    }

    /// A small text file in the library; its id.
    async fn text(&self, who: &str, name: &str, words: &str, more: Value) -> String {
        let (s, v) = self.send(who, name, words.as_bytes(), more).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["id"].as_str().unwrap().to_owned()
    }

    async fn bytes(&self, who: Option<&str>, path: &str) -> (StatusCode, Vec<u8>) {
        let res = self
            .h
            .raw(Method::GET, path, Body::empty(), None, who)
            .await;
        let s = res.status();
        let b = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        (s, b.to_vec())
    }

    async fn content(&self, who: &str, id: &str, more: &str) -> (StatusCode, Vec<u8>) {
        let path = format!("/api/o/{ORG}/library/files/{id}/content{more}");
        self.bytes(Some(who), &path).await
    }

    /// What other portals were told, oldest first: the event's last word and its data.
    async fn told(&self, kind: &str) -> Vec<(String, Value)> {
        use futures::TryStreamExt;
        let rows: Vec<Document> = self
            .h
            .records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": { "$regex": format!("^uploads\\.{kind}\\.") } })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        rows.iter()
            .map(|d| {
                let e: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
                let word = e["type"].as_str().unwrap().rsplit('.').next().unwrap();
                (word.to_owned(), e["data"].clone())
            })
            .collect()
    }

    /// Another portal tells about one of its files.
    async fn tell(&self, portal: &str, word: &str, at: &str, id: &str, values: Value) {
        let mut ev = Envelope::new(
            &format!("{portal}.files.{word}"),
            portal,
            ORG,
            "mia@acme.com",
            0,
            json!({ "id": id, "title": values["name"], "values": values, "changed": [], "source": null }),
        );
        ev.occurred_at = at.into();
        self.h.send(ev).await;
    }

    /// Outside: no session, the key of the upload in a header. The body is sent as JSON text.
    async fn outside(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        key: &str,
    ) -> (StatusCode, Value) {
        self.h
            .call_with(
                method,
                &format!("/api/u{path}"),
                body,
                None,
                &[("x-upload-key", key)],
            )
            .await
    }

    async fn rules(&self, surface: &str, values: Value) -> Value {
        self.ok(
            &self.owner,
            Method::PUT,
            &format!("/rules/{surface}"),
            json!({ "values": values }),
        )
        .await
    }
}

fn problem(v: &Value) -> String {
    match v["fields"].as_object() {
        Some(f) => f
            .iter()
            .map(|(k, m)| format!("{k}: {}", m.as_str().unwrap()))
            .collect::<Vec<_>>()
            .join("; "),
        None => v["error"].as_str().unwrap_or_default().to_owned(),
    }
}

async fn world() -> World {
    let ext = Uploads {
        importer: Importer { local: true },
    };
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(ext))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(org_event("globex", 1, "Globex")).await;
    for (who, role) in [("olga", "owner"), ("max", "member"), ("mia", "member")] {
        let email = format!("{who}@acme.com");
        h.send(member_event(ORG, &email, role, &["uploads"], 1))
            .await;
    }
    h.send(member_event(
        "globex",
        "gus@globex.com",
        "owner",
        &["uploads"],
        1,
    ))
    .await;
    World {
        h,
        owner: sso("olga@acme.com", false),
        max: sso("max@acme.com", false),
        mia: sso("mia@acme.com", false),
    }
}

fn names(v: &Value) -> Vec<&str> {
    v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect()
}

fn actions(v: &Value) -> Vec<&str> {
    v["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["action"].as_str().unwrap())
        .collect()
}

// Uploading

#[tokio::test]
async fn a_large_file_arrives_in_parts_and_reads_back_whole_or_in_ranges() {
    let w = world().await;
    let bytes: Vec<u8> = png(800, 600, PART * 2 + 99)
        .into_iter()
        .enumerate()
        .map(|(i, b)| {
            if i > 30 {
                u8::try_from(i % 251).unwrap()
            } else {
                b
            }
        })
        .collect();
    let (s, f) = w.send(&w.max, "Team photo.png", &bytes, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{f}");
    assert_eq!(
        (&f["width"], &f["height"], &f["kind"]),
        (&json!(800), &json!(600), &json!("image"))
    );
    assert_eq!(f["visibility"], "team");
    assert_eq!(f["canChange"], true);
    let id = f["id"].as_str().unwrap();
    assert_eq!(
        w.content(&w.mia, id, "").await,
        (StatusCode::OK, bytes.clone())
    );

    let path = format!("/api/o/{ORG}/library/files/{id}/content");
    let from = PART - 5;
    let req = Request::builder()
        .uri(&path)
        .header("cookie", format!("dashapp_sso={}", w.mia))
        .header("range", format!("bytes={from}-{}", PART + 4))
        .body(Body::empty())
        .unwrap();
    let res = w.h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        res.headers()[header::CONTENT_RANGE],
        format!("bytes {from}-{}/{}", PART + 4, bytes.len())
    );
    assert_eq!(
        res.headers()[header::CONTENT_DISPOSITION],
        "inline; filename=\"Team photo.png\"; filename*=UTF-8''Team%20photo.png"
    );
    let got = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(got, bytes[from..PART + 5]);
    w.h.drop().await;
}

#[tokio::test]
async fn missing_and_wrong_parts_are_refused_and_a_finished_upload_answers_again() {
    let w = world().await;
    let bytes = png(10, 10, PART + 10);
    let (_, s) = w
        .post(
            &w.max,
            "/uploads",
            json!({ "name": "a.png", "size": bytes.len() }),
        )
        .await;
    let id = s["id"].as_str().unwrap();
    assert_eq!(s["parts"], 2);
    let finish = format!("/uploads/{id}/finish");
    assert_eq!(
        w.part(&w.max, id, 0, &bytes[..PART]).await,
        StatusCode::NO_CONTENT
    );
    let (st, v) = w.post(&w.max, &finish, json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(
        problem(&v),
        "Only 1 of 2 parts arrived. Send the missing ones and finish again."
    );
    assert_eq!(
        w.part(&w.max, id, 1, b"short").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        w.part(&w.max, id, 2, b"x").await,
        StatusCode::BAD_REQUEST,
        "no such part"
    );
    assert_eq!(
        w.part(&w.mia, id, 1, &bytes[PART..]).await,
        StatusCode::NOT_FOUND,
        "someone else's upload"
    );
    assert_eq!(
        w.part(&w.max, id, 1, &bytes[PART..]).await,
        StatusCode::NO_CONTENT
    );
    let first = w.ok(&w.max, Method::POST, &finish, json!({})).await;
    let again = w.ok(&w.max, Method::POST, &finish, json!({})).await;
    assert_eq!(first["id"], again["id"]);
    assert_eq!(w.get(&w.max, "/files").await["total"], 1);
    assert_eq!(
        w.part(&w.max, id, 1, &bytes[PART..]).await,
        StatusCode::NOT_FOUND,
        "nothing more goes into a finished one"
    );

    let (_, s) = w
        .post(&w.max, "/uploads", json!({ "name": "b.png", "size": 10 }))
        .await;
    let path = format!("/uploads/{}", s["id"].as_str().unwrap());
    let (st, _) = w.call(&w.max, Method::DELETE, &path, None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = w.call(&w.max, Method::DELETE, &path, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn an_upload_that_stopped_halfway_goes_on_from_there() {
    let w = world().await;
    let bytes = png(10, 10, PART * 2 + 10);
    let new = json!({ "name": "a.png", "size": bytes.len() });
    let (_, s) = w.post(&w.max, "/uploads", new).await;
    let path = format!("/uploads/{}", s["id"].as_str().unwrap());
    let id = s["id"].as_str().unwrap();
    w.part(&w.max, id, 1, &bytes[PART..PART * 2]).await;
    let v = w.get(&w.max, &path).await;
    assert_eq!((&v["parts"], &v["missing"]), (&json!(3), &json!([0, 2])));
    let (st, _) = w.call(&w.mia, Method::GET, &path, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "not hers");
    w.part(&w.max, id, 0, &bytes[..PART]).await;
    w.part(&w.max, id, 2, &bytes[PART * 2..]).await;
    assert_eq!(w.get(&w.max, &path).await["missing"], json!([]));

    // While it is being finished it can be neither finished again nor stopped.
    let sessions = w.h.records.db.collection::<Document>("upload_sessions");
    let state = async |word: &str| {
        sessions
            .update_one(doc! { "_id": id }, doc! { "$set": { "status": word } })
            .await
            .unwrap();
    };
    state("busy").await;
    let finish = format!("{path}/finish");
    let (st, v) = w.post(&w.max, &finish, json!({})).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    let (st, _) = w.call(&w.max, Method::DELETE, &path, None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    state("open").await;
    let (st, f) = w.post(&w.max, &finish, json!({})).await;
    assert_eq!(st, StatusCode::OK, "{f}");
    assert_eq!(f["size"], bytes.len());
    w.h.drop().await;
}

#[tokio::test]
async fn unfinished_uploads_count_against_the_space() {
    let w = world().await;
    w.rules("portals", json!({ "storageLimitMb": 3 })).await;
    let mib = 1024 * 1024;
    let start = async |who: &str, size: usize| {
        w.post(
            who,
            "/uploads",
            json!({ "name": "a.zip", "size": size * mib }),
        )
        .await
    };
    let (s, first) = start(&w.max, 2).await;
    assert_eq!(s, StatusCode::CREATED, "{first}");
    let (s, v) = start(&w.mia, 2).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        problem(&v).starts_with("The library is full: it may hold 3 MB."),
        "{v}"
    );
    let made = w
        .ok(
            &w.max,
            Method::POST,
            "/links",
            link(json!({ "askName": false, "maxMb": 3, "kinds": ["archive"] })),
        )
        .await;
    let body = json!({ "token": token_of(&made), "name": "a.zip", "size": 2 * mib });
    let (s, _) = w
        .outside(Method::POST, "/start", Some(body.clone()), "")
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // The first one gives up: there is room again, and the link kept its place.
    let id = first["id"].as_str().unwrap();
    w.call(&w.max, Method::DELETE, &format!("/uploads/{id}"), None)
        .await;
    let (s, v) = w.outside(Method::POST, "/start", Some(body), "").await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (id, key) = (v["id"].as_str().unwrap(), v["key"].as_str().unwrap());
    let (s, v) = w.outside(Method::GET, &format!("/{id}"), None, key).await;
    assert_eq!(
        (s, v["missing"].as_array().unwrap().len()),
        (StatusCode::OK, (2 * mib).div_ceil(PART))
    );
    let (s, _) = w
        .outside(Method::GET, &format!("/{id}"), None, "wrong")
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_rules_hold_for_what_really_arrives() {
    let w = world().await;
    w.rules(
        "portals",
        json!({ "imageMaxMb": 1, "imageFormats": ["png"], "videoFormats": [], "maxSide": 500, "storageLimitMb": 2 }),
    )
    .await;
    let mb = 1024 * 1024;
    for (name, bytes, why) in [
        (
            "big.png",
            png(10, 10, mb + 1),
            "This image is just over 1 MB; the largest taken here is 1 MB.",
        ),
        ("a.gif", b"GIF89a".to_vec(), "GIF files are not taken here."),
        (
            "a.mp4",
            b"\0\0\0\x18ftypisom0000".to_vec(),
            "Videos are not taken here.",
        ),
        ("wide.png", png(501, 10, 64), "the longest side may be 500"),
        ("noext", png(501, 10, 64), "the longest side may be 500"),
        ("fake.png", b"MZ\x90 a program".to_vec(), "damaged"),
        (
            "page.html",
            b"<html>".to_vec(),
            "does not take this type of file",
        ),
        ("empty.png", Vec::new(), "empty"),
        // The name says picture, the bytes say sound.
        ("song.png", b"ID3 a song".to_vec(), ""),
    ] {
        let (s, v) = w.send(&w.max, name, &bytes, json!({})).await;
        if why.is_empty() {
            assert_eq!(v["kind"], "audio", "the bytes decide, not the name");
            continue;
        }
        assert_eq!(s, StatusCode::BAD_REQUEST, "{name}");
        assert!(problem(&v).contains(why), "{name}: {v}");
    }
    let left =
        w.h.records
            .db
            .collection::<Document>("upload_sessions")
            .count_documents(doc! { "status": { "$ne": "done" } })
            .await
            .unwrap();
    assert_eq!(left, 0, "refused uploads leave nothing behind");

    for n in 0..2 {
        let (s, v) = w
            .send(
                &w.max,
                &format!("{n}.png"),
                &png(10, 10, mb - 100),
                json!({}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let (s, v) = w
        .send(&w.max, "more.png", &png(10, 10, 900), json!({}))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(problem(&v).starts_with("The library is full: it may hold 2 MB."));
    w.h.drop().await;
}

#[tokio::test]
async fn the_same_bytes_are_pointed_out_and_odd_choices_refused() {
    let w = world().await;
    let a = w.text(&w.max, "notes.txt", "Hello there", json!({})).await;
    let (_, b) = w.send(&w.max, "copy.txt", b"Hello there", json!({})).await;
    assert_eq!(b["sameAs"], json!({ "id": a, "name": "notes.txt" }));
    let d = w.get(&w.max, &format!("/files/{a}")).await;
    assert_eq!(d["copies"][0]["name"], "copy.txt");

    let (s, v) = w
        .send(&w.max, "a.txt", b"hi", json!({ "folder": "nope" }))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    let (s, v) = w
        .send(&w.max, "a.txt", b"hi", json!({ "visibility": "world" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(problem(&v), "visibility: Choose private, team or public.");
    let gus = sso("gus@globex.com", false);
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/library/files"),
            None,
            Some(&gus),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "another organization");
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/globex/library/files/{a}"),
            None,
            Some(&gus),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

// The library

#[tokio::test]
async fn private_files_are_seen_by_their_owner_and_admins_only() {
    let w = world().await;
    let id = w
        .text(
            &w.max,
            "salary.txt",
            "secret",
            json!({ "visibility": "private" }),
        )
        .await;
    let path = format!("/files/{id}");
    let (s, _) = w.call(&w.mia, Method::GET, &path, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(w.content(&w.mia, &id, "").await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.get(&w.mia, "/files").await["total"], 0);
    assert_eq!(w.get(&w.max, "/files").await["total"], 1);
    assert_eq!(w.get(&w.owner, &path).await["canChange"], true);
    assert!(
        w.told("files").await.is_empty(),
        "nobody hears about a private file"
    );

    w.ok(&w.max, Method::PUT, &path, json!({ "visibility": "team" }))
        .await;
    assert_eq!(w.get(&w.mia, &path).await["canChange"], false);
    let (s, v) = w
        .call(&w.mia, Method::PUT, &path, Some(json!({ "name": "x" })))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(problem(&v).starts_with("Only the person who uploaded this file"));
    w.ok(
        &w.max,
        Method::PUT,
        &path,
        json!({ "visibility": "private" }),
    )
    .await;
    let told = w.told("files").await;
    let words: Vec<(&str, &Value)> = told
        .iter()
        .map(|(a, d)| (a.as_str(), &d["title"]))
        .collect();
    assert_eq!(
        words,
        [
            ("updated", &json!("salary.txt")),
            ("deleted", &json!("Private file"))
        ]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_file_is_renamed_moved_noted_and_every_step_is_in_its_history() {
    let w = world().await;
    let folder = w
        .ok(&w.max, Method::POST, "/folders", json!({ "name": "Brand" }))
        .await;
    let sub = w
        .ok(
            &w.max,
            Method::POST,
            "/folders",
            json!({ "name": "Logos", "parent": folder["id"] }),
        )
        .await;
    let id = w.text(&w.max, "logo.txt", "a logo", json!({})).await;
    let path = format!("/files/{id}");
    let f = w
        .ok(
            &w.max,
            Method::PUT,
            &path,
            json!({ "name": "New logo", "folder": sub["id"], "note": " For print " }),
        )
        .await;
    assert_eq!(f["name"], "New logo.txt", "the extension stays");
    assert_eq!(f["folderPath"], "Brand / Logos");
    assert_eq!(f["note"], "For print");
    let detail = |action: &str| {
        f["history"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["action"] == action)
            .unwrap()["detail"]
            .clone()
    };
    assert_eq!(detail("renamed"), "logo.txt → New logo.txt");
    assert_eq!(detail("moved"), "Library → Brand / Logos");
    assert_eq!(detail("noted"), "For print");
    let same = w
        .ok(
            &w.max,
            Method::PUT,
            &path,
            json!({ "name": "New logo.TXT", "folder": sub["id"] }),
        )
        .await;
    assert_eq!(same["name"], "New logo.TXT");
    let cleared = w
        .ok(
            &w.max,
            Method::PUT,
            &path,
            json!({ "folder": null, "note": null }),
        )
        .await;
    assert_eq!(
        (&cleared["folder"], &cleared["note"]),
        (&Value::Null, &Value::Null)
    );
    let long = "x".repeat(1001);
    for (body, why) in [
        (json!({ "name": " " }), "name: Enter a name."),
        (
            json!({ "visibility": "all" }),
            "visibility: Choose private, team or public.",
        ),
        (
            json!({ "note": long }),
            "note: Use at most 1000 characters.",
        ),
    ] {
        let (s, v) = w.call(&w.max, Method::PUT, &path, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(problem(&v), why);
    }
    let told = w.told("files").await;
    assert_eq!(told[0].0, "created");
    assert_eq!(
        told[0].1["values"]["url"],
        format!(
            "{}/api/o/{ORG}/library/files/{id}/content",
            portal_url("uploads")
        )
    );
    assert_eq!(told[1].0, "updated");
    assert_eq!(told[1].1["changed"], json!(["name", "folder", "note"]));

    assert_eq!(w.content(&w.mia, &id, "?download=1").await.1, b"a logo");
    let f = w.get(&w.max, &path).await;
    assert_eq!(f["downloads"], 1);
    assert_eq!(f["history"][0]["action"], "downloaded");
    assert_eq!(f["history"][0]["by"], "mia@acme.com");
    assert!(f["people"]["mia@acme.com"].is_string());
    w.h.drop().await;
}

#[tokio::test]
async fn files_are_found_by_words_kind_size_person_folder_and_day() {
    let w = world().await;
    let folder = w
        .ok(&w.max, Method::POST, "/folders", json!({ "name": "Q1" }))
        .await;
    let fid = folder["id"].as_str().unwrap();
    w.text(
        &w.max,
        "Plan (final).txt",
        "a longer text",
        json!({ "folder": fid }),
    )
    .await;
    w.text(&w.mia, "b.csv", "a,b", json!({})).await;
    w.send(&w.mia, "c.png", &png(5, 5, 5000), json!({})).await;
    w.tell(
        "crm",
        "created",
        "2020-01-02T10:00:00Z",
        "f1",
        json!({ "name": "lead.pdf", "mime": "application/pdf", "size": 70, "uploadedBy": "max@acme.com" }),
    )
    .await;
    let find = async |q: &str| {
        let v = w
            .get(&w.owner, &format!("/files?sort=name&dir=asc&{q}"))
            .await;
        names(&v).into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(
        find("").await,
        ["b.csv", "c.png", "lead.pdf", "Plan (final).txt"]
    );
    assert_eq!(find("q=(FINAL)").await, ["Plan (final).txt"]);
    assert_eq!(find("q=mia%40acme").await, ["b.csv", "c.png"]);
    assert_eq!(find("kind=image,video").await, ["c.png"]);
    assert_eq!(find("portal=crm").await, ["lead.pdf"]);
    assert_eq!(
        find("person=MAX%40acme.com").await,
        ["lead.pdf", "Plan (final).txt"]
    );
    assert_eq!(find(&format!("folder={fid}")).await, ["Plan (final).txt"]);
    assert_eq!(find("folder=top").await, ["b.csv", "c.png"]);
    assert_eq!(find("minSize=60&maxSize=100").await, ["lead.pdf"]);
    assert_eq!(find("to=2020-12-31").await, ["lead.pdf"]);
    assert_eq!(find("from=2020-01-02&to=2020-01-02").await, ["lead.pdf"]);
    assert_eq!(
        find("visibility=team").await,
        ["b.csv", "c.png", "Plan (final).txt"]
    );
    let page = w
        .get(&w.owner, "/files?sort=size&dir=desc&pageSize=1&page=2")
        .await;
    assert_eq!(
        (names(&page), &page["total"]),
        (vec!["lead.pdf"], &json!(4))
    );
    for bad in [
        "view=old",
        "kind=hat",
        "visibility=x",
        "source=x",
        "from=soon",
        "sort=color",
        "pageSize=0",
    ] {
        let (s, _) = w
            .call(&w.owner, Method::GET, &format!("/files?{bad}"), None)
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn folders_nest_move_and_hand_their_files_up_when_deleted() {
    let w = world().await;
    let make = async |name: &str, parent: Value| {
        w.ok(
            &w.max,
            Method::POST,
            "/folders",
            json!({ "name": name, "parent": parent }),
        )
        .await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let a = make("A", Value::Null).await;
    let b = make("B", json!(a)).await;
    let c = make("C", json!(b)).await;
    let file = w.text(&w.max, "x.txt", "x", json!({ "folder": b })).await;
    let t = w.get(&w.mia, "/folders").await;
    assert_eq!(t["items"].as_array().unwrap().len(), 3);
    assert_eq!(
        (&t["items"][1]["files"], &t["items"][1]["canChange"]),
        (&json!(1), &json!(false))
    );
    for (who, path, body, want) in [
        (
            &w.max,
            format!("/folders/{a}"),
            json!({ "parent": c }),
            "parent: A folder cannot go inside itself.",
        ),
        (
            &w.max,
            format!("/folders/{a}"),
            json!({ "name": "a/b" }),
            "name: A folder's name cannot contain / or \\.",
        ),
        (
            &w.max,
            format!("/folders/{a}"),
            json!({ "name": "" }),
            "name: Enter a name.",
        ),
        (
            &w.mia,
            format!("/folders/{a}"),
            json!({ "name": "Z" }),
            "Only the person who made this folder or an admin can change it.",
        ),
        (
            &w.max,
            "/folders/none".into(),
            json!({ "name": "Z" }),
            "This folder does not exist.",
        ),
    ] {
        let (s, v) = w.call(who, Method::PUT, &path, Some(body)).await;
        assert!(s.is_client_error());
        assert_eq!(problem(&v), want);
    }
    let (_, v) = w.post(&w.mia, "/folders", json!({ "name": " a " })).await;
    assert_eq!(
        problem(&v),
        "name: There is already a folder with this name here."
    );
    let moved = w
        .ok(
            &w.owner,
            Method::PUT,
            &format!("/folders/{c}"),
            json!({ "parent": null, "name": "Sea" }),
        )
        .await;
    assert_eq!(
        (&moved["parent"], &moved["name"]),
        (&Value::Null, &json!("Sea"))
    );
    w.ok(
        &w.max,
        Method::PUT,
        &format!("/folders/{c}"),
        json!({ "parent": b, "name": "a" }),
    )
    .await;
    // B holds a folder named like the one it sits in: that one may take its place.
    let (s, v) = w
        .call(&w.max, Method::DELETE, &format!("/folders/{b}"), None)
        .await;
    assert_eq!((s, &v["moved"]), (StatusCode::OK, &json!(1)));
    let f = w.get(&w.max, &format!("/files/{file}")).await;
    assert_eq!(f["folder"], json!(a));
    make("Twin", json!(a)).await;
    make("twin", Value::Null).await;
    let (_, v) = w
        .call(&w.max, Method::DELETE, &format!("/folders/{a}"), None)
        .await;
    assert!(problem(&v).starts_with("\"Twin\" cannot move up"));

    let mut deep = Value::Null;
    for n in 0..10 {
        deep = json!(make(&format!("d{n}"), deep).await);
    }
    let (_, v) = w
        .post(&w.max, "/folders", json!({ "name": "d11", "parent": deep }))
        .await;
    assert_eq!(problem(&v), "parent: Folders go at most 10 deep.");
    let (_, v) = w
        .call(
            &w.max,
            Method::PUT,
            &format!("/folders/{a}"),
            Some(json!({ "parent": deep })),
        )
        .await;
    assert_eq!(problem(&v), "parent: Folders go at most 10 deep.");
    let (_, v) = w
        .post(&w.max, "/folders", json!({ "name": "x".repeat(81) }))
        .await;
    assert_eq!(problem(&v), "name: Use at most 80 characters.");
    w.h.drop().await;
}

#[tokio::test]
async fn deleting_needs_a_reason_and_the_trash_gives_back_or_lets_go() {
    let w = world().await;
    let id = w.text(&w.max, "old.txt", "old", json!({})).await;
    let at = |what: &str| format!("/files/{id}/{what}");
    for (reason, why) in [
        ("no", "reason: Say why in a few words.".to_owned()),
        (
            &"x".repeat(501),
            "reason: Use at most 500 characters.".to_owned(),
        ),
    ] {
        let (s, v) = w
            .post(&w.max, &at("delete"), json!({ "reason": reason }))
            .await;
        assert_eq!((s, problem(&v)), (StatusCode::UNPROCESSABLE_ENTITY, why));
    }
    let (s, _) = w
        .post(&w.mia, &at("delete"), json!({ "reason": "not mine" }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.post(&w.max, &at("restore"), json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "it is not in the trash");
    let (_, v) = w
        .post(&w.owner, &at("purge"), json!({ "reason": "right away" }))
        .await;
    assert_eq!(problem(&v), "Put the file in the trash first.");
    w.ok(
        &w.max,
        Method::POST,
        &at("delete"),
        json!({ "reason": "Out of date" }),
    )
    .await;
    assert_eq!(w.get(&w.max, "/files").await["total"], 0);
    assert_eq!(
        w.get(&w.mia, "/files?view=trash").await["total"],
        0,
        "only one's own trash"
    );
    let t = w.get(&w.max, "/files?view=trash").await;
    assert_eq!(t["rows"][0]["deleteReason"], "Out of date");
    assert_eq!(t["rows"][0]["deletedBy"], "max@acme.com");
    assert_eq!(w.content(&w.mia, &id, "").await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.content(&w.max, &id, "").await.0, StatusCode::OK);
    let (s, _) = w
        .call(
            &w.max,
            Method::PUT,
            &format!("/files/{id}"),
            Some(json!({ "name": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.ok(&w.max, Method::POST, &at("restore"), json!({})).await;
    let f = w.get(&w.max, &format!("/files/{id}")).await;
    assert_eq!(actions(&f), ["restored", "deleted", "uploaded"]);
    assert_eq!(f["history"][1]["reason"], "Out of date");
    w.ok(
        &w.max,
        Method::POST,
        &at("delete"),
        json!({ "reason": "Again" }),
    )
    .await;
    let (s, _) = w
        .post(&w.max, &at("purge"), json!({ "reason": "for good" }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "admins only");
    w.ok(
        &w.owner,
        Method::POST,
        &at("purge"),
        json!({ "reason": "for good" }),
    )
    .await;
    assert_eq!(w.content(&w.owner, &id, "").await.0, StatusCode::NOT_FOUND);
    for left in ["file_chunks", "file_history", "files"] {
        let n =
            w.h.records
                .db
                .collection::<Document>(left)
                .count_documents(doc! {})
                .await
                .unwrap();
        assert_eq!(n, 0, "{left}");
    }
    let told: Vec<String> = w.told("files").await.into_iter().map(|t| t.0).collect();
    assert_eq!(
        told,
        ["created", "deleted", "updated", "deleted", "deleted"]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn new_bytes_keep_older_versions_as_many_as_the_rules_say() {
    let w = world().await;
    w.rules("portals", json!({ "keepVersions": 2 })).await;
    let id = w.text(&w.max, "v.txt", "one", json!({})).await;
    for (words, edit) in [("two", false), ("three", true), ("four", false)] {
        let (s, v) = w
            .send(
                &w.max,
                "v.txt",
                words.as_bytes(),
                json!({ "replace": id, "edit": edit }),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["id"], json!(id));
    }
    let path = format!("/files/{id}");
    let f = w.get(&w.max, &path).await;
    assert_eq!(f["version"], 4);
    let kept = |f: &Value| {
        f["versions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["n"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(&f), [3, 2]);
    assert_eq!(actions(&f), ["replaced", "edited", "replaced", "uploaded"]);
    assert_eq!(w.content(&w.max, &id, "?v=2").await.1, b"two");
    assert_eq!(
        w.content(&w.max, &id, "?v=1").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.content(&w.max, &id, "?v=3&download=1").await.1, b"three");
    let back = w
        .ok(
            &w.max,
            Method::POST,
            &format!("{path}/versions/2/restore"),
            json!({}),
        )
        .await;
    assert_eq!(
        (back["version"].clone(), kept(&back)),
        (json!(5), vec![4, 3])
    );
    assert_eq!(back["history"][1]["detail"], "Version 3");
    assert_eq!(w.content(&w.max, &id, "").await.1, b"two");
    let (s, _) = w
        .post(&w.max, &format!("{path}/versions/1/restore"), json!({}))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // A picture in place of the text: the name follows the type.
    let (_, v) = w
        .send(&w.max, "p.png", &png(4, 4, 64), json!({ "replace": id }))
        .await;
    assert_eq!((&v["name"], &v["kind"]), (&json!("v.png"), &json!("image")));
    let (s, _) = w
        .send(&w.mia, "v.txt", b"mine now", json!({ "replace": id }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn a_public_file_opens_for_anyone_until_it_is_taken_back() {
    let w = world().await;
    let id = w
        .text(
            &w.max,
            "menu.txt",
            "Soup",
            json!({ "visibility": "public" }),
        )
        .await;
    let path = format!("/files/{id}");
    let url = w.get(&w.mia, &path).await["publicUrl"]
        .as_str()
        .unwrap()
        .to_owned();
    let local = url.strip_prefix(&portal_url("uploads")).unwrap().to_owned();
    assert_eq!(
        w.bytes(None, &local).await,
        (StatusCode::OK, b"Soup".to_vec())
    );
    w.ok(&w.max, Method::PUT, &path, json!({ "visibility": "team" }))
        .await;
    assert_eq!(w.bytes(None, &local).await.0, StatusCode::NOT_FOUND);
    let f = w
        .ok(
            &w.max,
            Method::PUT,
            &path,
            json!({ "visibility": "public" }),
        )
        .await;
    assert_ne!(f["publicUrl"], json!(url), "a new address");
    assert_eq!(w.bytes(None, &local).await.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

/// The path of a file's public address on this server.
fn public_path(f: &Value) -> String {
    let url = f["publicUrl"].as_str().unwrap();
    url.strip_prefix(&portal_url("uploads")).unwrap().to_owned()
}

/// How many days from now a time in an answer is, rounded.
fn days_away(v: &Value) -> i64 {
    let at = DateTime::parse_rfc3339_str(v.as_str().unwrap()).unwrap();
    let ms = at.timestamp_millis() - DateTime::now().timestamp_millis();
    (ms + 43_200_000) / 86_400_000
}

#[tokio::test]
async fn a_public_address_ends_is_renewed_and_changes_when_asked() {
    let w = world().await;
    let id = w
        .text(
            &w.max,
            "menu.txt",
            "Soup",
            json!({ "visibility": "public" }),
        )
        .await;
    let path = format!("/files/{id}");
    let put = async |body: Value| w.ok(&w.max, Method::PUT, &path, body).await;
    let f = w.get(&w.max, &path).await;
    assert_eq!(days_away(&f["publicUntil"]), 30);
    let local = public_path(&f);

    for (body, why) in [
        (json!({ "publicDays": 0 }), "from 1 to 365"),
        (json!({ "publicDays": 366 }), "from 1 to 365"),
        (
            json!({ "visibility": "team", "publicDays": 5 }),
            "Make it public first",
        ),
        (
            json!({ "visibility": "private", "newAddress": true }),
            "Make it public first",
        ),
    ] {
        let (s, v) = w.call(&w.max, Method::PUT, &path, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(problem(&v).contains(why), "{v}");
    }
    let (s, _) = w
        .call(&w.mia, Method::PUT, &path, Some(json!({ "publicDays": 9 })))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Opened twice; a player's later parts do not count.
    for range in [None, Some("bytes=0-1"), Some("bytes=2-3")] {
        let mut req = Request::builder().uri(&local);
        if let Some(r) = range {
            req = req.header("range", r);
        }
        let res =
            w.h.app
                .clone()
                .oneshot(req.body(Body::empty()).unwrap())
                .await
                .unwrap();
        assert!(res.status().is_success());
        assert_eq!(res.headers()["x-robots-tag"], "noindex");
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    }
    let f = put(json!({ "publicDays": 90 })).await;
    assert_eq!(public_path(&f), local, "renewed, the same address");
    assert_eq!(days_away(&f["publicUntil"]), 90);
    assert_eq!(f["publicOpens"], 2);
    let f = put(json!({ "newAddress": true })).await;
    assert_ne!(public_path(&f), local);
    assert_eq!(f["publicOpens"], 0);
    assert_eq!(w.bytes(None, &local).await.0, StatusCode::NOT_FOUND);
    let local = public_path(&f);
    assert_eq!(w.bytes(None, &local).await.0, StatusCode::OK);
    assert_eq!(
        actions(&f)[..2],
        ["public-address", "public-until"],
        "each is in the history"
    );

    // Its day comes: closed at once, and the next clean-up says so.
    w.h.records
        .db
        .collection::<Document>("files")
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "publicUntil": DateTime::now() } },
        )
        .await
        .unwrap();
    assert_eq!(w.bytes(None, &local).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.get(&w.max, &path).await["publicUrl"], Value::Null);
    w.h.run_schedules().await;
    let f = w.get(&w.max, &path).await;
    assert_eq!(
        (&f["visibility"], &f["publicUntil"]),
        (&json!("team"), &Value::Null)
    );
    assert_eq!(f["history"][0]["action"], "public-ended");
    let told = w.told("files").await;
    let changed: Vec<&Value> = told.iter().map(|(_, d)| &d["changed"]).collect();
    assert_eq!(
        changed[1..],
        [
            &json!(["publicLink"]),
            &json!(["publicLink"]),
            &json!(["visibility"])
        ]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn public_files_from_before_addresses_ended_get_an_end() {
    let w = world().await;
    let id = w
        .text(&w.max, "a.txt", "a", json!({ "visibility": "public" }))
        .await;
    let db = &w.h.records.db;
    db.collection::<Document>("files")
        .update_one(
            doc! { "_id": &id },
            doc! { "$unset": { "publicUntil": "" } },
        )
        .await
        .unwrap();
    crate::library::date_public(&w.h.records).await.unwrap();
    let f = w.get(&w.max, &format!("/files/{id}")).await;
    assert_eq!(days_away(&f["publicUntil"]), 365);
    w.h.drop().await;
}

#[tokio::test]
async fn an_uploaded_file_never_runs_here_and_its_readers_are_known() {
    let w = world().await;
    let id = w.text(&w.max, "a.txt", "a", json!({})).await;
    let pdf = w.text(&w.max, "a.pdf", "%PDF-1.4 x", json!({})).await;
    for (id, sandboxed) in [(&id, true), (&pdf, false)] {
        let res =
            w.h.raw(
                Method::GET,
                &format!("/api/o/{ORG}/library/files/{id}/content"),
                Body::empty(),
                None,
                Some(&w.mia),
            )
            .await;
        let rules = res.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(rules.starts_with("default-src 'none'"), "{rules}");
        assert_eq!(rules.contains("sandbox"), sandboxed);
        assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    }
    // A small picture in a list is no reading, nor is the owner's own look; another person counts once a day.
    for (who, more) in [
        (&w.mia, ""),
        (&w.max, "?open=1"),
        (&w.mia, "?open=1"),
        (&w.mia, "?open=1"),
        (&w.owner, "?open=1"),
    ] {
        assert_eq!(w.content(who, &id, more).await.0, StatusCode::OK);
    }
    let f = w.get(&w.max, &format!("/files/{id}")).await;
    let who: Vec<&Value> = f["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| h["action"] == "opened")
        .map(|h| &h["by"])
        .collect();
    assert_eq!(who, [&json!("olga@acme.com"), &json!("mia@acme.com")]);
    w.h.drop().await;
}

#[tokio::test]
async fn many_files_change_at_once_and_each_failure_says_why() {
    let w = world().await;
    let a = w.text(&w.max, "a.txt", "a", json!({})).await;
    let b = w.text(&w.mia, "b.txt", "b", json!({})).await;
    let folder = w
        .ok(&w.max, Method::POST, "/folders", json!({ "name": "F" }))
        .await;
    let ids = json!([a, b]);
    let v = w
        .ok(
            &w.max,
            Method::POST,
            "/bulk",
            json!({ "ids": ids, "action": "move", "folder": folder["id"] }),
        )
        .await;
    assert_eq!(v["done"], 1);
    assert_eq!(v["failed"][0]["id"], json!(b));
    assert!(
        v["failed"][0]["error"]
            .as_str()
            .unwrap()
            .starts_with("Only the person")
    );
    let all = async |body: Value| {
        let mut body = body;
        body["ids"] = ids.clone();
        w.ok(&w.owner, Method::POST, "/bulk", body).await["done"].clone()
    };
    assert_eq!(
        all(json!({ "action": "share", "visibility": "public", "days": 7 })).await,
        2
    );
    let f = w.get(&w.max, &format!("/files/{a}")).await;
    assert_eq!(days_away(&f["publicUntil"]), 7);
    assert_eq!(
        all(json!({ "action": "delete", "reason": "spring cleaning" })).await,
        2
    );
    assert_eq!(all(json!({ "action": "restore" })).await, 2);
    assert_eq!(
        all(json!({ "action": "delete", "reason": "again" })).await,
        2
    );
    assert_eq!(
        all(json!({ "action": "purge", "reason": "for good" })).await,
        2
    );
    let (_, v) = w
        .post(
            &w.max,
            "/bulk",
            json!({ "ids": [a], "action": "share", "visibility": "x" }),
        )
        .await;
    assert_eq!(v["failed"][0]["error"], "This file does not exist.");
    for body in [
        json!({ "ids": [], "action": "restore" }),
        json!({ "ids": vec!["x"; 201], "action": "restore" }),
        json!({ "ids": ["x"], "action": "delete", "reason": "" }),
        json!({ "ids": ["x"], "action": "shred" }),
    ] {
        let (s, _) = w.post(&w.max, "/bulk", body).await;
        assert!(s.is_client_error());
    }
    w.h.drop().await;
}

// Upload links

fn link(more: Value) -> Value {
    let mut v = json!({ "title": "Event photos", "message": " Thank you ", "folder": null, "visibility": "team",
        "kinds": ["image", "document"], "maxFiles": 1, "maxMb": 2, "days": 7, "askName": true });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn token_of(v: &Value) -> String {
    v["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .into()
}

#[tokio::test]
async fn someone_outside_sends_a_file_through_a_link_once() {
    let w = world().await;
    let made = w.ok(&w.max, Method::POST, "/links", link(json!({}))).await;
    let token = token_of(&made);
    let page = format!("/api/t/{token}");
    let (s, p) = w.h.call(Method::GET, &page, None, None).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let text = p.to_string();
    assert!(
        text.contains("Event photos") && text.contains("\"left\":1") && text.contains("pdf"),
        "{text}"
    );
    assert!(
        text.contains("\"compressImages\":") && text.contains("\"shrinkTo\":"),
        "{text}"
    );

    let words = json!("Hello from outside");
    let size = words.to_string().len();
    let start = |more: Value| {
        let mut v = json!({ "token": token, "name": "note.txt", "size": size,
            "senderName": "Ravi", "senderEmail": "ravi@example.com" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let post = async |body: Value| w.outside(Method::POST, "/start", Some(body), "").await;
    for (more, why) in [
        (json!({ "token": "nope" }), "does not work any more"),
        (json!({ "senderName": "" }), "Enter your name."),
        (
            json!({ "senderEmail": "ravi" }),
            "Enter your email address.",
        ),
        (
            json!({ "name": "a.mp4" }),
            "does not take this kind of file (video)",
        ),
        (
            json!({ "size": 3 * 1024 * 1024 }),
            "the largest this link takes is 2 MB",
        ),
        (json!({ "size": 0 }), "empty"),
    ] {
        let (s, v) = post(start(more)).await;
        assert!(s.is_client_error());
        assert!(problem(&v).contains(why), "{v}");
    }
    let (s, up) = post(start(json!({}))).await;
    assert_eq!(s, StatusCode::CREATED, "{up}");
    let (id, key) = (up["id"].as_str().unwrap(), up["key"].as_str().unwrap());
    let (_, v) = post(start(json!({}))).await;
    assert_eq!(
        problem(&v),
        "This link has taken all the files it can.",
        "its one place is taken"
    );
    let part = format!("/{id}/parts/0");
    let (s, _) = w
        .outside(Method::PUT, &part, Some(words.clone()), "wrong")
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Giving up frees the place.
    let (s, _) = w
        .outside(Method::DELETE, &format!("/{id}"), None, key)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    let (_, up) = post(start(json!({}))).await;
    let (id, key) = (up["id"].as_str().unwrap(), up["key"].as_str().unwrap());
    let (s, _) = w
        .outside(Method::PUT, &format!("/{id}/parts/0"), Some(words), key)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, v) = w
        .outside(Method::POST, &format!("/{id}/finish"), Some(json!({})), key)
        .await;
    assert_eq!(
        (s, v),
        (StatusCode::OK, json!({ "name": "note.txt", "size": size }))
    );
    let files = w.get(&w.max, "/files").await;
    let f = &files["rows"][0];
    assert_eq!(f["sender"], "Ravi <ravi@example.com>");
    assert_eq!(f["owner"], "max@acme.com");
    assert_eq!(f["source"], "link");
    let links = w.get(&w.owner, "/links").await;
    assert_eq!(links["items"][0]["status"], "full");
    assert_eq!(links["items"][0]["files"], 1);
    assert!(links["items"][0]["lastAt"].is_string());
    let through = links["items"][0]["id"].as_str().unwrap();
    for (query, found) in [
        (format!("link={through}"), 1),
        ("link=other".into(), 0),
        ("source=link".into(), 1),
        ("source=import".into(), 0),
    ] {
        let v = w.get(&w.max, &format!("/files?{query}")).await;
        assert_eq!(v["total"], found, "{query}");
    }
    assert_eq!(w.get(&w.mia, "/links").await["items"], json!([]));
    let (_, v) = post(start(json!({}))).await;
    assert_eq!(problem(&v), "This link has taken all the files it can.");
    w.h.drop().await;
}

#[tokio::test]
async fn links_are_checked_stopped_and_held_to_the_websites_rules() {
    let w = world().await;
    let (s, v) = w
        .post(
            &w.max,
            "/links",
            link(json!({ "title": "", "message": "x".repeat(1001), "visibility": "public", "kinds": ["hat"],
                "maxFiles": 0, "maxMb": 201, "days": 91 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"].as_object().unwrap().len(), 7);
    w.rules("website", json!({ "imageFormats": [] })).await;
    let (_, v) = w
        .post(&w.max, "/links", link(json!({ "kinds": ["image"] })))
        .await;
    assert_eq!(
        problem(&v),
        "kinds: The upload rules for the website allow none of these."
    );
    let made = w
        .ok(
            &w.max,
            Method::POST,
            "/links",
            link(json!({ "maxFiles": 3, "askName": false })),
        )
        .await;
    let start =
        |name: &str, size: usize| json!({ "token": token_of(&made), "name": name, "size": size });
    let post = async |body: Value| w.outside(Method::POST, "/start", Some(body), "").await;
    let (_, v) = post(start("a.png", 10)).await;
    assert_eq!(problem(&v), "Images are not taken here.");
    // It promised nothing in its name and turns out to be something the link does not take.
    let (_, up) = post(start("sound", 5)).await;
    let (id, key) = (up["id"].as_str().unwrap(), up["key"].as_str().unwrap());
    w.outside(
        Method::PUT,
        &format!("/{id}/parts/0"),
        Some(json!(12345)),
        key,
    )
    .await;
    let (s, _) = w
        .outside(Method::POST, &format!("/{id}/finish"), Some(json!({})), key)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (_, up) = post(start("a.txt", 5)).await;
    let (id, key) = (up["id"].as_str().unwrap(), up["key"].as_str().unwrap());
    w.outside(
        Method::PUT,
        &format!("/{id}/parts/0"),
        Some(json!(12345)),
        key,
    )
    .await;
    let path = format!("/links/{}/revoke", made["id"].as_str().unwrap());
    let (s, _) = w.post(&w.mia, &path, json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "not hers");
    assert_eq!(
        w.ok(&w.max, Method::POST, &path, json!({})).await["status"],
        "revoked"
    );
    let (_, v) = w
        .outside(Method::POST, &format!("/{id}/finish"), Some(json!({})), key)
        .await;
    assert_eq!(problem(&v), "This link was stopped.");
    let (s, _) = post(start("b.txt", 5)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

// Importing

async fn site() -> String {
    let app = axum::Router::new()
        .route("/pic%20one.png", get(|| async { png(30, 20, PART + 7) }))
        .route("/download", get(|| async { png(30, 20, 100) }))
        .route(
            "/go",
            get(|| async { Redirect::temporary("/pic%20one.png") }),
        )
        .route(
            "/far",
            get(|| async { Redirect::temporary(&format!("/{}", "x".repeat(600))) }),
        )
        .route("/page.html", get(|| async { "<html>" }))
        .route("/empty.png", get(|| async { "" }))
        .route(
            "/huge.zip",
            get(|| async { [b"PK\x03\x04".to_vec(), vec![0; 2_000_000]].concat() }),
        )
        .route(
            "/endless.zip",
            get(|| async {
                let part = || Ok::<_, std::io::Error>(vec![7_u8; 300_000]);
                Body::from_stream(futures::stream::iter((0..9).map(move |_| part())))
            }),
        );
    let on = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", on.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(on, app).await });
    at
}

#[tokio::test]
async fn a_public_link_is_copied_into_the_library() {
    let w = world().await;
    let at = site().await;
    let import = async |body: Value| w.post(&w.max, "/import", body).await;
    let (s, f) =
        import(json!({ "url": format!("{at}/pic%20one.png"), "visibility": "private" })).await;
    assert_eq!(s, StatusCode::CREATED, "{f}");
    assert_eq!(f["name"], "pic one.png");
    assert_eq!((&f["width"], &f["source"]), (&json!(30), &json!("import")));
    assert_eq!(f["size"], PART + 7);
    let id = f["id"].as_str().unwrap();
    assert_eq!(w.content(&w.max, id, "").await.1, png(30, 20, PART + 7));
    let d = w.get(&w.max, &format!("/files/{id}")).await;
    assert_eq!(d["history"][0]["detail"], format!("{at}/pic%20one.png"));
    let (_, f) = import(json!({ "url": format!("{at}/download") })).await;
    assert_eq!(f["name"], "download.png", "the type brings the extension");
    let (_, f) = import(json!({ "url": format!("{at}/download"), "name": "Cover.png" })).await;
    assert_eq!(f["name"], "Cover.png");
    let small: serde_json::Map<String, Value> = ["image", "video", "audio", "document", "archive"]
        .iter()
        .map(|k| (format!("{k}MaxMb"), json!(1)))
        .collect();
    w.rules("portals", json!(small)).await;
    for (path, why) in [
        ("/go", "leads on to http://127.0.0.1"),
        ("/far", "leads somewhere else"),
        ("/missing.png", "answered 404"),
        ("/page.html", "does not take this type"),
        ("/empty.png", "empty file"),
        ("/huge.zip", "larger than 1 MB"),
        ("/endless.zip", "larger than 1 MB"),
    ] {
        let (s, v) = import(json!({ "url": format!("{at}{path}") })).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{path}");
        assert!(problem(&v).contains(why), "{path}: {v}");
    }
    let (_, v) = import(json!({ "url": "http://127.0.0.1:1/x.png" })).await;
    assert_eq!(problem(&v), "The other site could not be reached.");
    let left =
        w.h.records
            .db
            .collection::<Document>("upload_sessions")
            .count_documents(doc! { "status": { "$ne": "done" } })
            .await
            .unwrap();
    assert_eq!(left, 0);
    w.h.drop().await;
}

// The other portals' files

#[tokio::test]
async fn other_portals_files_follow_their_events_in_any_order() {
    let w = world().await;
    let crm = async |word: &str, at: &str, values: Value| {
        w.tell("crm", word, at, "f1", values).await;
    };
    let file = |name: &str, record: Value| {
        json!({ "name": name, "mime": "image/png", "size": 40, "width": 4, "height": 3, "module": "leads",
            "field": "logo", "record": record, "uploadedBy": "max@acme.com",
            "url": "https://crm.dashapp.cloud/api/o/acme/files/f1" })
    };
    crm(
        "updated",
        "2026-01-01T10:05:00Z",
        file("b.png", json!("r1")),
    )
    .await;
    // Older news arrives late: nothing changes.
    crm(
        "created",
        "2026-01-01T10:00:00Z",
        file("a.png", json!(null)),
    )
    .await;
    // The same news again: nothing changes either.
    crm(
        "updated",
        "2026-01-01T10:05:00Z",
        file("b.png", json!("r1")),
    )
    .await;
    let f = w.get(&w.max, "/files/crm-f1").await;
    assert_eq!(
        (&f["name"], &f["record"], &f["canChange"]),
        (&json!("b.png"), &json!("r1"), &json!(false))
    );
    assert_eq!(f["url"], "https://crm.dashapp.cloud/api/o/acme/files/f1");
    assert_eq!(actions(&f), ["uploaded"]);
    let mut free = file("c.png", json!(null));
    free["module"] = Value::Null;
    crm("updated", "2026-01-02T10:00:00Z", free).await;
    let f = w.get(&w.max, "/files/crm-f1").await;
    assert_eq!(actions(&f).len(), 3);
    assert!(actions(&f).contains(&"unlinked") && actions(&f).contains(&"renamed"));

    let (s, _) = w.call(&w.mia, Method::GET, "/files/crm-f1", None).await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "a member sees other portals' files only when they uploaded them"
    );
    let (s, v) = w
        .call(
            &w.owner,
            Method::PUT,
            "/files/crm-f1",
            Some(json!({ "name": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(problem(&v).contains("another portal (crm)"));
    assert_eq!(
        w.content(&w.owner, "crm-f1", "").await.0,
        StatusCode::BAD_REQUEST
    );

    crm(
        "deleted",
        "2026-01-03T10:00:00Z",
        json!({ "name": "c.png" }),
    )
    .await;
    crm(
        "created",
        "2026-01-02T09:00:00Z",
        file("a.png", json!("r1")),
    )
    .await;
    assert_eq!(w.get(&w.owner, "/files").await["total"], 0);
    assert_eq!(
        w.get(&w.owner, "/files?view=trash").await["total"],
        0,
        "it comes back in its own portal"
    );
    crm(
        "created",
        "2026-01-04T09:00:00Z",
        file("c.png", json!("r2")),
    )
    .await;
    let f = w.get(&w.owner, "/files/crm-f1").await;
    assert!(actions(&f).contains(&"restored") && actions(&f).contains(&"linked"));

    // Our own words come back to us, and other events use the same shape: both are left alone.
    w.tell(
        "uploads",
        "created",
        "2026-01-01T10:00:00Z",
        "f2",
        file("x", json!(null)),
    )
    .await;
    w.tell(
        "crm",
        "counted",
        "2026-01-01T10:00:00Z",
        "f3",
        file("x", json!(null)),
    )
    .await;
    w.tell(
        "hr",
        "deleted",
        "2026-01-01T10:00:00Z",
        "f4",
        json!({ "name": "x" }),
    )
    .await;
    assert_eq!(w.get(&w.owner, "/files").await["total"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn the_other_portals_are_folders_of_their_own() {
    let w = world().await;
    for (portal, id, module, size, by) in [
        ("crm", "f1", json!("leads"), 40, "max"),
        ("crm", "f2", json!("leads"), 2, "mia"),
        ("crm", "f3", json!(null), 5, "max"),
        ("hr", "f4", json!("people"), 7, "mia"),
    ] {
        let values = json!({ "name": format!("{id}.png"), "mime": "image/png", "size": size, "module": module,
            "field": "logo", "record": null, "uploadedBy": format!("{by}@acme.com") });
        w.tell(portal, "created", "2026-01-01T10:00:00Z", id, values)
            .await;
    }
    w.text(&w.max, "own.txt", "own", json!({})).await;
    let v = w.get(&w.owner, "/folders").await;
    assert_eq!(
        v["portals"],
        json!([
            { "portal": "crm", "files": 3, "bytes": 47, "modules": [
                { "module": null, "files": 1, "bytes": 5 }, { "module": "leads", "files": 2, "bytes": 42 }] },
            { "portal": "hr", "files": 1, "bytes": 7, "modules": [{ "module": "people", "files": 1, "bytes": 7 }] },
        ])
    );
    let find = async |q: &str| {
        let v = w
            .get(&w.owner, &format!("/files?sort=name&dir=asc&{q}"))
            .await;
        names(&v).join(" ")
    };
    assert_eq!(find("portal=crm&module=leads").await, "f1.png f2.png");
    assert_eq!(find("portal=crm&module=none").await, "f3.png");
    assert_eq!(find("module=none").await, "f3.png", "not the library's own");
    assert_eq!(find("source=portal&portal=hr").await, "f4.png");
    // Everyone gets only the folders of files they may see.
    let seen = w.get(&w.mia, "/folders").await;
    let files = w.get(&w.mia, "/files?portal=crm,hr").await;
    let counted: i64 = seen["portals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["files"].as_i64().unwrap())
        .sum();
    assert_eq!(files["total"], counted);
    assert!(counted < 4);
    w.h.drop().await;
}

#[tokio::test]
async fn a_new_organization_gets_rules_presets_and_one_call_for_files() {
    let w = world().await;
    w.h.send(org_event(ORG, 2, "Acme again")).await;
    let asked = w.told("sync-requests").await;
    assert_eq!(asked.len(), 2, "once for each organization");
    let r = w.get(&w.max, "/rules").await;
    assert_eq!(r["surfaces"].as_array().unwrap().len(), 3);
    assert_eq!(r["surfaces"][0]["values"]["imageMaxMb"], 15);
    assert_eq!(r["surfaces"][0]["version"], 1);
    assert_eq!(r["presets"].as_array().unwrap().len(), 7);
    assert_eq!(r["ceilings"]["video"], 200);
    let (s, _) = w.post(&w.max, "/sync", json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.post(&w.owner, "/sync", json!({ "portal": "hr" })).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let asked = w.told("sync-requests").await;
    assert_eq!(asked[2].1["values"], json!({ "portal": "hr" }));
    w.h.drop().await;
}

// Rules and presets

#[tokio::test]
async fn admins_change_the_rules_and_other_portals_hear_of_it() {
    let w = world().await;
    let (s, _) = w
        .call(
            &w.max,
            Method::PUT,
            "/rules/mobile",
            Some(json!({ "values": { "imageMaxMb": 5 } })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let saved = w
        .rules("mobile", json!({ "imageMaxMb": 5, "title": "Mine" }))
        .await;
    assert_eq!(saved["values"]["imageMaxMb"], 5);
    assert_eq!(saved["values"]["title"], "Mobile app");
    assert_eq!(saved["version"], 2);
    let told = w.told("upload-rules").await;
    let last = told.last().unwrap();
    assert_eq!(last.0, "updated");
    assert_eq!(last.1["values"]["surface"], "mobile");
    assert_eq!(last.1["values"]["imageMaxMb"], 5);
    let put = async |surface: &str, body: Value| {
        w.call(
            &w.owner,
            Method::PUT,
            &format!("/rules/{surface}"),
            Some(body),
        )
        .await
    };
    let (s, v) = put(
        "mobile",
        json!({ "values": { "imageMaxMb": 6 }, "version": 1 }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let (s, _) = put("fridge", json!({ "values": {} })).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v) = put(
        "portals",
        json!({ "values": { "imageMaxMb": 51, "imageQuality": 5, "shrinkTo": 10, "trashDays": 1.5,
            "imageFormats": [], "videoFormats": null, "audioFormats": [], "documentFormats": [], "archiveFormats": [] } }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let bad: Vec<&String> = v["fields"].as_object().unwrap().keys().collect();
    assert_eq!(
        bad,
        [
            "imageFormats",
            "imageMaxMb",
            "imageQuality",
            "shrinkTo",
            "trashDays"
        ]
    );
    let (s, _) = put("portals", json!({ "values": { "imageFormats": ["bmp"] } })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // The records API shows them and never writes them.
    let (s, _) =
        w.h.call(
            Method::POST,
            &format!("/api/o/{ORG}/m/upload-rules"),
            Some(json!({ "values": { "title": "x", "surface": "portals" } })),
            Some(&w.owner),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn admins_keep_the_crop_presets() {
    let w = world().await;
    let shape = |name: &str, width: i64| json!({ "name": name, "width": width, "height": 400, "active": true });
    let (s, _) = w.post(&w.max, "/presets", shape("Card", 600)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let made = w
        .ok(&w.owner, Method::POST, "/presets", shape("Card", 600))
        .await;
    let path = format!("/presets/{}", made["id"].as_str().unwrap());
    for (name, width) in [("Card", 600), ("Thin", 4), ("", 600)] {
        let (s, v) = w.post(&w.owner, "/presets", shape(name, width)).await;
        assert!(s.is_client_error(), "{name}: {v}");
    }
    let v = w
        .ok(&w.owner, Method::PUT, &path, shape("Big card", 900))
        .await;
    assert_eq!(v["values"]["width"], 900);
    let (s, _) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    for method in [Method::DELETE, Method::PUT] {
        let (s, _) = w
            .call(&w.owner, method, &path, Some(shape("Card", 600)))
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
    let names: Vec<Value> = w.get(&w.max, "/rules").await["presets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].clone())
        .collect();
    assert_eq!(names.len(), 7);
    w.h.drop().await;
}

// Storage

#[tokio::test]
async fn the_storage_page_adds_up_what_a_person_may_see() {
    let w = world().await;
    w.rules("portals", json!({ "storageLimitMb": 10 })).await;
    let a = w.text(&w.max, "a.txt", "12345", json!({})).await;
    w.send(&w.max, "a.txt", b"1234567890", json!({ "replace": a }))
        .await;
    w.text(&w.mia, "b.txt", "123", json!({ "visibility": "private" }))
        .await;
    let gone = w.text(&w.mia, "c.txt", "1234", json!({})).await;
    w.ok(
        &w.mia,
        Method::POST,
        &format!("/files/{gone}/delete"),
        json!({ "reason": "a mistake" }),
    )
    .await;
    w.tell(
        "crm",
        "created",
        "2020-01-02T10:00:00Z",
        "f1",
        json!({ "name": "lead.png", "mime": "image/png", "size": 1000, "uploadedBy": "zoe@acme.com" }),
    )
    .await;
    let v = w.get(&w.owner, "/storage?days=7").await;
    assert_eq!((&v["files"], &v["bytes"]), (&json!(3), &json!(1018)));
    assert_eq!(v["library"], json!({ "files": 2, "bytes": 18 }));
    assert_eq!(v["trash"], json!({ "files": 1, "bytes": 4 }));
    assert_eq!(
        (&v["used"], &v["limit"]),
        (&json!(22), &json!(10 * 1024 * 1024))
    );
    assert_eq!(
        v["portals"][0],
        json!({ "key": "crm", "files": 1, "bytes": 1000 })
    );
    assert_eq!(v["kinds"][0]["key"], "image");
    assert_eq!(
        v["sources"],
        json!([{ "key": "portal", "files": 1, "bytes": 1000 }, { "key": "upload", "files": 2, "bytes": 18 }])
    );
    assert_eq!(v["people"][0]["key"], "zoe@acme.com");
    assert_eq!(v["people"][1]["key"], "max@acme.com");
    assert_eq!(v["largest"][0]["name"], "lead.png");
    let growth = v["growth"].as_array().unwrap();
    assert_eq!(growth.len(), 7);
    assert_eq!(growth[6]["files"], 2, "the old one came before this week");
    let v = w.get(&w.max, "/storage").await;
    assert_eq!((&v["files"], &v["everyone"]), (&json!(1), &json!(false)));
    let (s, _) = w.call(&w.max, Method::GET, "/storage?days=8", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn the_hourly_clean_up_empties_old_trash_and_unfinished_uploads() {
    let w = world().await;
    let id = w.text(&w.max, "a.txt", "a", json!({})).await;
    let kept = w.text(&w.max, "b.txt", "b", json!({})).await;
    w.ok(
        &w.max,
        Method::POST,
        &format!("/files/{id}/delete"),
        json!({ "reason": "old one" }),
    )
    .await;
    let made = w
        .ok(
            &w.max,
            Method::POST,
            "/links",
            link(json!({ "askName": false })),
        )
        .await;
    let body = json!({ "token": token_of(&made), "name": "x.txt", "size": 5 });
    w.outside(Method::POST, "/start", Some(body.clone()), "")
        .await;
    let db = &w.h.records.db;
    let past = DateTime::from_millis(DateTime::now().timestamp_millis() - 31 * 86_400_000);
    db.collection::<Document>("files")
        .update_one(doc! { "_id": &id }, doc! { "$set": { "deletedAt": past } })
        .await
        .unwrap();
    // Every upload is old now; one of them stopped halfway through being finished.
    db.collection::<Document>("upload_sessions")
        .update_many(doc! {}, doc! { "$set": { "createdAt": past } })
        .await
        .unwrap();
    db.collection::<Document>("upload_sessions")
        .update_one(
            doc! { "name": "b.txt" },
            doc! { "$set": { "status": "busy" } },
        )
        .await
        .unwrap();
    assert!(
        w.h.run_schedules()
            .await
            .contains(&"uploads-clean".to_owned())
    );
    let (s, _) = w
        .call(&w.owner, Method::GET, &format!("/files/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        w.content(&w.max, &kept, "").await.1,
        b"b",
        "a kept file keeps its bytes"
    );
    let (s, _) = w.outside(Method::POST, "/start", Some(body), "").await;
    assert_eq!(s, StatusCode::CREATED, "the link has its place back");
    w.h.drop().await;
}

// MCP

#[tokio::test]
async fn the_tools_do_what_the_pages_do() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let mut call = async |name: &str, more: Value| {
        let mut args = json!({ "org": ORG });
        for (k, v) in more.as_object().unwrap() {
            args[k] = v.clone();
        }
        mcp.call(name, args).await
    };
    let why = "asked by the owner";
    let folder = call("create_folder", json!({ "name": "Press", "reason": why }))
        .await
        .unwrap();
    let f = call(
        "upload_file",
        json!({ "name": "kit.txt", "base64": STANDARD.encode("hello"), "folder": folder["id"], "reason": why }),
    )
    .await
    .unwrap();
    let id = f["id"].as_str().unwrap().to_owned();
    assert_eq!(f["folderPath"], "Press");
    let read = call("read_file", json!({ "id": id })).await.unwrap();
    assert_eq!(read["base64"], STANDARD.encode("hello"));
    assert_eq!(
        call("list_files", json!({ "search": "kit", "pageSize": 5 }))
            .await
            .unwrap()["total"],
        1
    );
    let f = call(
        "change_file",
        json!({ "id": id, "name": "Press kit", "folder": "top", "note": "New", "visibility": "public", "reason": why }),
    )
    .await
    .unwrap();
    assert_eq!(
        (&f["name"], &f["folder"]),
        (&json!("Press kit.txt"), &Value::Null)
    );
    assert_eq!(f["history"][0]["reason"], why);
    let first = f["publicUrl"].clone();
    let f = call(
        "change_file",
        json!({ "id": id, "publicDays": 3, "newAddress": true, "reason": why }),
    )
    .await
    .unwrap();
    assert_eq!(days_away(&f["publicUntil"]), 3);
    assert_ne!(f["publicUrl"], first);
    let from = call(
        "list_files",
        json!({ "source": "upload", "module": "none" }),
    )
    .await;
    assert_eq!(from.unwrap()["total"], 0, "none of another portal");
    call(
        "upload_file",
        json!({ "name": "kit.txt", "base64": STANDARD.encode("hello 2"), "replace": id, "reason": why }),
    )
    .await
    .unwrap();
    let f = call(
        "restore_file_version",
        json!({ "id": id, "version": 1, "reason": why }),
    )
    .await
    .unwrap();
    assert_eq!(f["version"], 3);
    assert_eq!(
        call("get_file", json!({ "id": id })).await.unwrap()["versions"][0]["n"],
        2
    );
    let at = site().await;
    let f = call(
        "import_file_from_link",
        json!({ "url": format!("{at}/download"), "reason": why }),
    )
    .await
    .unwrap();
    assert_eq!(f["name"], "download.png");

    let bad = call(
        "delete_files",
        json!({ "ids": [id], "reason": "cleaning up" }),
    )
    .await;
    assert!(bad.is_err(), "it must be confirmed");
    let sure = |more: Value| {
        let mut v = json!({ "reason": "cleaning up", "confirm": true });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    for (tool, args) in [
        ("delete_files", sure(json!({ "ids": [id] }))),
        ("restore_files", json!({ "ids": [id], "reason": why })),
        ("delete_files", sure(json!({ "ids": [id] }))),
        ("delete_files_for_good", sure(json!({ "ids": [id] }))),
    ] {
        assert_eq!(call(tool, args).await.unwrap()["done"], 1, "{tool}");
    }
    let sub = call(
        "create_folder",
        json!({ "name": "Old", "parent": folder["id"], "reason": why }),
    )
    .await
    .unwrap();
    let sub = call(
        "change_folder",
        json!({ "id": sub["id"], "name": "Older", "parent": "top", "reason": why }),
    )
    .await
    .unwrap();
    assert_eq!(
        (&sub["name"], &sub["parent"]),
        (&json!("Older"), &Value::Null)
    );
    call("delete_folder", sure(json!({ "id": sub["id"] })))
        .await
        .unwrap();
    let folders = call("list_folders", json!({})).await.unwrap();
    assert_eq!(folders["items"][0]["path"], "Press");
    assert_eq!(folders["portals"], json!([]));

    let mut input = link(json!({}));
    input["reason"] = json!(why);
    let made = call("create_upload_link", input).await.unwrap();
    assert!(
        made["url"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{}/s/", portal_url("uploads")))
    );
    let links = call("list_upload_links", json!({})).await.unwrap();
    assert_eq!(links["items"][0]["title"], "Event photos");
    let l = call(
        "stop_upload_link",
        json!({ "id": made["id"], "reason": why }),
    )
    .await
    .unwrap();
    assert_eq!(l["status"], "revoked");

    let r = call(
        "save_upload_rules",
        sure(json!({ "surface": "website", "changes": { "videoMaxMb": 20 } })),
    )
    .await
    .unwrap();
    assert_eq!(r["values"]["videoMaxMb"], 20);
    let p = call(
        "save_crop_preset",
        json!({ "name": "Card", "width": 600, "height": 400, "reason": why }),
    )
    .await
    .unwrap();
    call("delete_crop_preset", sure(json!({ "id": p["id"] })))
        .await
        .unwrap();
    assert_eq!(
        call("get_upload_rules", json!({})).await.unwrap()["surfaces"][2]["values"]["videoMaxMb"],
        20
    );
    assert_eq!(call("storage_report", json!({})).await.unwrap()["files"], 1);
    let asked = call("sync_files", json!({ "portal": "hr", "reason": why }))
        .await
        .unwrap();
    assert_eq!(asked["asked"], "hr");
    assert!(
        call(
            "upload_file",
            json!({ "name": "x.txt", "base64": "***", "reason": why })
        )
        .await
        .is_err()
    );
    assert!(
        call("read_file", json!({ "id": "crm-none" }))
            .await
            .is_err()
    );
    drop(mcp);
    w.h.drop().await;
}

// Media organizer

#[tokio::test]
async fn the_organizer_plans_files_them_and_takes_it_back() {
    let w = world().await;
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            "/organizer",
            Some(json!({ "rule": "kind" })),
        )
        .await;
    assert_eq!(
        (s, problem(&v).as_str()),
        (StatusCode::BAD_REQUEST, "There are no files to organize.")
    );
    let note = w.text(&w.max, "note.txt", "a", json!({})).await;
    let pic = w
        .send(&w.mia, "pic.png", &png(40, 30, 200), json!({}))
        .await
        .1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (kept, _) = (w.text(&w.max, "kept.txt", "k", json!({})).await, ());

    // Only owners and admins.
    for (m, p) in [(Method::GET, "/organizer"), (Method::GET, "/organizer/x")] {
        let (s, _) = w.call(&w.max, m, p, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    let (s, _) = w
        .post(&w.max, "/organizer", json!({ "rule": "kind" }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for (body, want) in [
        (
            json!({ "rule": "weather" }),
            "rule: Choose one of the ways to organize.",
        ),
        (
            json!({ "rule": "kind", "scope": "some" }),
            "scope: Choose unfiled files or all files.",
        ),
    ] {
        let (s, v) = w.post(&w.owner, "/organizer", body).await;
        assert_eq!(
            (s, problem(&v).as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, want)
        );
    }

    // A preview moves nothing.
    let plan = w
        .ok(
            &w.owner,
            Method::POST,
            "/organizer",
            json!({ "rule": "kind" }),
        )
        .await;
    assert_eq!(
        (&plan["status"], &plan["dryRun"], &plan["counts"]["pending"]),
        (&json!("planned"), &json!(true), &json!(3))
    );
    let run = plan["id"].as_str().unwrap().to_owned();
    let mut to: Vec<&str> = plan["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["to"].as_str().unwrap())
        .collect();
    to.sort_unstable();
    assert_eq!(to, ["Documents", "Documents", "Images"]);
    assert_eq!(
        w.get(&w.owner, &format!("/files/{note}")).await["folder"],
        Value::Null
    );
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/organizer/{run}/rollback"),
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (s, problem(&v).as_str()),
        (
            StatusCode::CONFLICT,
            "Only a run that was applied can be rolled back."
        )
    );

    // One file is moved by hand after the preview: it is left alone.
    let hand = w
        .ok(&w.max, Method::POST, "/folders", json!({ "name": "Mine" }))
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.ok(
        &w.max,
        Method::PUT,
        &format!("/files/{kept}"),
        json!({ "folder": hand }),
    )
    .await;
    let done = w
        .ok(
            &w.owner,
            Method::POST,
            &format!("/organizer/{run}/apply"),
            json!({}),
        )
        .await;
    assert_eq!(
        (
            &done["status"],
            &done["counts"]["done"],
            &done["counts"]["failed"]
        ),
        (&json!("applied"), &json!(2), &json!(1))
    );
    let failed = w
        .get(
            &w.owner,
            &format!("/organizer/{run}?status=failed&pageSize=10"),
        )
        .await;
    assert_eq!(failed["total"], 1);
    assert_eq!(
        failed["files"][0]["error"],
        "The file was moved since the preview."
    );
    let tree = w.get(&w.owner, "/folders").await;
    let made: Vec<&str> = tree["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert!(
        made.contains(&"Documents") && made.contains(&"Images") && made.contains(&"Mine"),
        "{made:?}"
    );
    assert_ne!(
        w.get(&w.owner, &format!("/files/{pic}")).await["folder"],
        Value::Null
    );
    assert_eq!(
        w.get(&w.owner, &format!("/files/{kept}")).await["folder"],
        json!(hand)
    );
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/organizer/{run}/apply"),
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (s, problem(&v).as_str()),
        (StatusCode::CONFLICT, "This run was already applied.")
    );

    // Another organization sees nothing of it.
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/globex/library/organizer/{run}"),
            None,
            Some(&sso("gus@globex.com", false)),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let listed = w.get(&w.owner, "/organizer").await;
    assert_eq!(listed["items"][0]["id"], json!(run));
    assert_eq!(listed["items"][0]["counts"]["done"], 2);
    assert_eq!(listed["rules"].as_array().unwrap().len(), 4);

    // Back to where they were; the folders it made go.
    let back = w
        .ok(
            &w.owner,
            Method::POST,
            &format!("/organizer/{run}/rollback"),
            json!({}),
        )
        .await;
    assert_eq!(
        (&back["status"], &back["counts"]["rolledBack"]),
        (&json!("rolled-back"), &json!(2))
    );
    assert_eq!(
        w.get(&w.owner, &format!("/files/{note}")).await["folder"],
        Value::Null
    );
    let left: Vec<String> = w.get(&w.owner, "/folders").await["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(left, ["Mine"]);
    assert!(actions(&w.get(&w.owner, &format!("/files/{note}")).await).contains(&"moved"));

    // Again by month and by person, applied at once, only for files in no folder.
    let month = w
        .ok(
            &w.owner,
            Method::POST,
            "/organizer",
            json!({ "rule": "kind-month", "dryRun": false }),
        )
        .await;
    assert_eq!(month["counts"]["done"], 2);
    assert!(month["files"][0]["to"].as_str().unwrap().contains(" / 20"));
    let person = w
        .ok(
            &w.owner,
            Method::POST,
            "/organizer",
            json!({ "rule": "person", "scope": "all", "dryRun": false }),
        )
        .await;
    assert_eq!(person["counts"]["done"], 3, "{person}");
    let again = w
        .post(
            &w.owner,
            "/organizer",
            json!({ "rule": "person", "scope": "all" }),
        )
        .await;
    assert_eq!(
        (again.0, problem(&again.1).as_str()),
        (
            StatusCode::BAD_REQUEST,
            "Every file is already where this rule puts it."
        )
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_organizer_has_tools() {
    let w = world().await;
    w.text(&w.max, "a.txt", "a", json!({})).await;
    let mut mcp = w.h.mcp().await;
    let mut call = async |name: &str, more: Value| {
        let mut args = json!({ "org": ORG });
        for (k, v) in more.as_object().unwrap() {
            args[k] = v.clone();
        }
        mcp.call(name, args).await
    };
    let why = "asked by the owner";
    let plan = call("organize_files", json!({ "rule": "month", "reason": why }))
        .await
        .unwrap();
    assert_eq!(plan["status"], "planned");
    let run = plan["id"].clone();
    assert_eq!(
        call("list_organizer_runs", json!({})).await.unwrap()["items"][0]["id"],
        run
    );
    assert_eq!(
        call("get_organizer_run", json!({ "run": run }))
            .await
            .unwrap()["files"][0]["name"],
        "a.txt"
    );
    assert!(
        call("apply_organizer_run", json!({ "run": run, "reason": why }))
            .await
            .is_err(),
        "must be confirmed"
    );
    let sure = |more: Value| {
        let mut v = json!({ "reason": why, "confirm": true });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let done = call("apply_organizer_run", sure(json!({ "run": run })))
        .await
        .unwrap();
    assert_eq!(done["counts"]["done"], 1);
    let back = call("rollback_organizer_run", sure(json!({ "run": run })))
        .await
        .unwrap();
    assert_eq!(back["status"], "rolled-back");
    assert!(
        call("get_organizer_run", json!({ "run": "none" }))
            .await
            .is_err()
    );
    drop(mcp);
    w.h.drop().await;
}

/// One of the platform's own services working for a person (the reel renderer keeping a video): it uploads and reads
/// what that person may, and nothing without the token or for somebody outside the organization.
#[tokio::test]
async fn a_service_of_the_platform_uploads_as_the_person_it_works_for() {
    use portal_engine::internal::{ACTOR, SERVICE, TEST_TOKEN};
    let w = world().await;
    let bearer = format!("Bearer {TEST_TOKEN}");
    let as_service = |actor: &str, method: Method, path: &str, body: Body, kind: &str| {
        Request::builder()
            .method(method)
            .uri(format!("/api/o/{ORG}/library{path}"))
            .header("x-portal-request", "1")
            .header("content-type", kind)
            .header("authorization", &bearer)
            .header(SERVICE, "reel-render")
            .header(ACTOR, actor)
            .body(body)
            .unwrap()
    };
    let send = |req: Request<Body>| async {
        let res = w.h.app.clone().oneshot(req).await.unwrap();
        let s = res.status();
        let b = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        (s, b.to_vec())
    };
    let json_of = |b: &[u8]| serde_json::from_slice::<Value>(b).unwrap_or(Value::Null);
    let video = b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom".repeat(20);
    let start = json!({ "name": "Spring sale v2.mp4", "size": video.len(), "visibility": "team" })
        .to_string();
    let json = "application/json";
    let (s, b) = send(as_service(
        "max@acme.com",
        Method::POST,
        "/uploads",
        Body::from(start.clone()),
        json,
    ))
    .await;
    assert_eq!(s, StatusCode::CREATED, "{}", String::from_utf8_lossy(&b));
    let id = json_of(&b)["id"].as_str().unwrap().to_owned();
    let raw = "application/octet-stream";
    let (s, _) = send(as_service(
        "max@acme.com",
        Method::PUT,
        &format!("/uploads/{id}/parts/0"),
        Body::from(video.clone()),
        raw,
    ))
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, b) = send(as_service(
        "max@acme.com",
        Method::GET,
        &format!("/uploads/{id}"),
        Body::empty(),
        json,
    ))
    .await;
    assert_eq!(
        (s, json_of(&b)["missing"].clone()),
        (StatusCode::OK, json!([]))
    );
    let (s, b) = send(as_service(
        "max@acme.com",
        Method::POST,
        &format!("/uploads/{id}/finish"),
        Body::from("{}"),
        json,
    ))
    .await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let file = json_of(&b);
    assert_eq!(
        (file["owner"].clone(), file["visibility"].clone()),
        (json!("max@acme.com"), json!("team"))
    );
    let fid = file["id"].as_str().unwrap();
    let (s, got) = send(as_service(
        "mia@acme.com",
        Method::GET,
        &format!("/files/{fid}/content"),
        Body::empty(),
        json,
    ))
    .await;
    assert_eq!((s, got), (StatusCode::OK, video.clone()));
    let (s, b) = send(as_service(
        "gus@globex.com",
        Method::POST,
        "/uploads",
        Body::from(start.clone()),
        json,
    ))
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{}", String::from_utf8_lossy(&b));
    let mut forged = as_service(
        "max@acme.com",
        Method::POST,
        "/uploads",
        Body::from(start),
        json,
    );
    forged.headers_mut().insert(
        "authorization",
        "Bearer not-the-platform-token".parse().unwrap(),
    );
    assert_eq!(send(forged).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        w.content(&w.max, fid, "").await.1,
        video,
        "people read it as usual"
    );
    w.h.drop().await;
}

/// With the switch on, what the team may see gets a copy in Google Drive through Integrations, once a version.
#[tokio::test]
async fn files_are_copied_to_the_drive_when_the_rules_say_so() {
    use crate::drive::{LINE, copy_org};
    use portal_engine::asks::serve;
    let w = world().await;
    let plan = w.text(&w.max, "plan.txt", "the plan", json!({})).await;
    let secret = w
        .text(
            &w.max,
            "secret.txt",
            "nobody",
            json!({ "visibility": "private" }),
        )
        .await;
    let soon = || tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    let run = || copy_org(&w.h.records, ORG, soon());
    let there = |_: &Value| Ok(json!({ "file": "d1", "link": "https://drive.google.com/d1" }));

    let (done, asked) = serve(&LINE, &w.h, ORG, run(), there).await;
    done.unwrap();
    assert!(asked.is_empty(), "off until an admin switches it on");
    w.rules("portals", json!({ "driveCopies": true })).await;

    let full = |_: &Value| Err("Google Drive is full.".to_owned());
    let (done, asked) = serve(&LINE, &w.h, ORG, run(), full).await;
    done.unwrap();
    assert_eq!(asked.len(), 1, "the private file stays here");
    assert_eq!(asked[0]["kind"], "drive.store");
    assert_eq!(
        (&asked[0]["args"]["name"], &asked[0]["args"]["folder"]),
        (&json!("plan.txt"), &json!("Documents"))
    );
    let v = w.get(&w.max, &format!("/files/{plan}")).await;
    assert_eq!(v["drive"]["error"], "Google Drive is full.");
    let (_, asked) = serve(&LINE, &w.h, ORG, run(), there).await;
    assert!(asked.is_empty(), "not tried again at once");
    crate::store::files(&w.h.records.db)
        .update_one(
            doc! { "_id": &plan },
            doc! { "$unset": { "drive.nextAt": "" } },
        )
        .await
        .unwrap();

    // While a copy is under way its address opens that file, for nobody but who was given it.
    let path = std::sync::Mutex::new(String::new());
    let (_, _) = serve(&LINE, &w.h, ORG, run(), |v| {
        let url = v["args"]["url"].as_str().unwrap();
        let at = url.strip_prefix(&portal_url("uploads")).unwrap();
        path.lock().unwrap().push_str(at);
        there(v)
    })
    .await;
    let path = path.into_inner().unwrap();
    assert_eq!(
        w.bytes(None, &path).await.0,
        StatusCode::NOT_FOUND,
        "the address ends with the copy"
    );
    let passes = crate::store::coll(&w.h.records.db, "drive_passes");
    let later = DateTime::from_millis(DateTime::now().timestamp_millis() + 60_000);
    for (pass, file) in [("open", &plan), ("private", &secret)] {
        passes
            .insert_one(
                doc! { "_id": pass, "org": ORG, "file": file, "version": 1_i64, "until": later },
            )
            .await
            .unwrap();
    }
    let (s, b) = w.bytes(None, "/api/drive-copies/open").await;
    assert_eq!((s, b), (StatusCode::OK, b"the plan".to_vec()));
    let (s, _) = w.bytes(None, "/api/drive-copies/private").await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let v = w.get(&w.max, &format!("/files/{plan}")).await;
    assert_eq!(
        (
            &v["drive"]["current"],
            &v["drive"]["link"],
            &v["drive"]["error"]
        ),
        (
            &json!(true),
            &json!("https://drive.google.com/d1"),
            &json!("")
        )
    );
    let (_, asked) = serve(&LINE, &w.h, ORG, run(), there).await;
    assert!(asked.is_empty(), "the Drive has it");
    w.h.drop().await;
}

/// A post's file opens for its network at an address of its own, which only the platform's own services can ask for.
#[tokio::test]
async fn a_file_of_a_post_gets_an_address_for_its_network() {
    use portal_engine::internal::{ACTOR, SERVICE, TEST_TOKEN};
    let w = world().await;
    let plan = w.text(&w.max, "The plan.txt", "the plan", json!({})).await;
    let secret = w
        .text(
            &w.max,
            "secret.txt",
            "nobody",
            json!({ "visibility": "private" }),
        )
        .await;
    let content = |id: &str| {
        format!(
            "{}/api/o/{ORG}/library/files/{id}/content",
            portal_url("uploads")
        )
    };
    let bearer = format!("Bearer {TEST_TOKEN}");
    let signed = [
        ("authorization", bearer.as_str()),
        (SERVICE, "marketing"),
        (ACTOR, "max@acme.com"),
    ];
    let route = format!("/api/internal/posting-address/{ORG}");
    let ask = |url: String| {
        let body = Some(json!({ "url": url }));
        w.h.call_with(Method::POST, &route, body, None, &signed)
    };
    let (s, v) = ask(content(&plan)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let url = v["url"].as_str().unwrap().to_owned();
    assert!(url.ends_with("/The-plan.txt"), "{url}");
    let path = url.strip_prefix(&portal_url("uploads")).unwrap();
    assert_eq!(
        w.bytes(None, path).await,
        (StatusCode::OK, b"the plan".to_vec())
    );
    // Sent again: the same address, by the file or by the address itself.
    assert_eq!(ask(content(&plan)).await.1["url"], url);
    assert_eq!(ask(url.clone()).await.1["url"], url);

    for gone in [
        content(&secret),
        content("nope"),
        "https://example.com/a.mp4".into(),
        format!("{}/api/posted-files/nope/a.mp4", portal_url("uploads")),
    ] {
        assert_eq!(ask(gone).await.0, StatusCode::NOT_FOUND);
    }
    let body = Some(json!({ "url": content(&plan) }));
    let (s, _) =
        w.h.call_with(Method::POST, &route, body, Some(&w.max), &[])
            .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "not there for people");
    crate::store::coll(&w.h.records.db, "posting_passes")
        .update_many(doc! {}, doc! { "$set": { "until": DateTime::now() } })
        .await
        .unwrap();
    assert_eq!(w.bytes(None, path).await.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}
