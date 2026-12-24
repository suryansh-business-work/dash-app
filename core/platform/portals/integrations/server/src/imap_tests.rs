//! An SMTP connection's inbox over IMAP, against a local stand-in of a mail server.

use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{conn, mock};
use crate::routes_tests::LIST;
use crate::{Integrations, mailbox, store};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, doc};
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufStream};
use tokio::net::TcpListener;

const TOLD: &str = "integrations.inbound-emails.created";
const ASHA: &str = "From: \"Rao, Asha\" <Asha@X.example>\r\nTo: Shop <shop@acme.example>\r\nCc: ravi@x.example\r\n\
    Subject: =?UTF-8?Q?Caf=C3=A9_order?=\r\nMessage-ID: <m2@x.example>\r\nIn-Reply-To: <m1@acme.example>\r\n\
    References: <m0@acme.example> <m1@acme.example>\r\nMIME-Version: 1.0\r\n\
    Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
    <p>Where is <b>A-1</b>?</p>\r\n--b\r\nContent-Type: image/png\r\nContent-Transfer-Encoding: base64\r\n\
    Content-Disposition: attachment; filename=\"photo.png\"\r\n\r\nAAAA\r\n--b--\r\n";
const BARE: &str = "From: no-reply@x.example\r\nSubject: News\r\n\r\nHello\r\n";
const OWN: &str = "From: shop@acme.example\r\nMessage-ID: <own@acme.example>\r\n\r\nMine\r\n";

/// What the server holds: `(number, how long ago it came in minutes, mail)`.
type Mails = Arc<Mutex<Vec<(u32, i64, &'static str)>>>;

fn stamp(minutes_ago: i64) -> String {
    let at = DateTime::from_millis(DateTime::now().timestamp_millis() - minutes_ago * 60_000);
    let at = at.try_to_rfc3339_string().unwrap();
    let month = at[5..7].parse::<usize>().unwrap();
    let months = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let month = &months[(month - 1) * 3..month * 3];
    format!("{}-{month}-{} {} +0000", &at[8..10], &at[..4], &at[11..19])
}

fn answer(what: &str, tag: &str, mails: &Mails) -> String {
    let mails = mails.lock().unwrap();
    let mut out = String::new();
    if what.starts_with("LOGIN") && !what.ends_with("\"shop@acme.example\" \"p\\\"w\"") {
        return format!("{tag} NO [AUTHENTICATIONFAILED] Wrong password\r\n");
    }
    if what == "EXAMINE INBOX" {
        out.push_str("* 3 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n");
    } else if what.starts_with("UID SEARCH SINCE ") {
        let ids: Vec<String> = mails.iter().map(|m| m.0.to_string()).collect();
        let _ = write!(out, "* SEARCH {}\r\n", ids.join(" "));
    } else if let Some(rest) = what.strip_prefix("UID FETCH ") {
        let (set, items) = rest.split_once(' ').unwrap();
        for (n, ago, raw) in mails.iter() {
            if !set.split(',').any(|x| x == n.to_string()) {
                continue;
            }
            let at = stamp(*ago);
            let _ = if items.contains("BODY.PEEK[]") {
                write!(
                    out,
                    "* 1 FETCH (UID {n} INTERNALDATE \"{at}\" BODY[]<0> {{{}}}\r\n{raw})\r\n",
                    raw.len()
                )
            } else {
                write!(out, "* 1 FETCH (UID {n} INTERNALDATE \"{at}\")\r\n")
            };
        }
    }
    format!("{out}{tag} OK done\r\n")
}

/// Starts a mail server: its port, and every command it got.
async fn server(mails: Mails) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = asked.clone();
    tokio::spawn(async move {
        while let Ok((line, _)) = listener.accept().await {
            let (mails, log) = (mails.clone(), log.clone());
            tokio::spawn(async move {
                let mut line = BufStream::new(line);
                line.write_all(b"* OK ready\r\n").await.unwrap();
                line.flush().await.unwrap();
                let mut got = String::new();
                while line.read_line(&mut got).await.is_ok_and(|n| n > 0) {
                    let (tag, what) = got.trim_end().split_once(' ').unwrap();
                    log.lock().unwrap().push(what.to_owned());
                    let said = answer(what, tag, &mails);
                    line.write_all(said.as_bytes()).await.unwrap();
                    line.flush().await.unwrap();
                    got.clear();
                }
            });
        }
    });
    (port, asked)
}

fn values(port: u16, password: &str) -> Value {
    json!({ "host": "smtp.acme.example", "port": "587", "security": "starttls", "username": "shop@acme.example",
        "password": password, "from_email": "Shop@acme.example", "read_mail": "yes", "imap_host": "localhost",
        "imap_port": port.to_string() })
}

async fn run(h: &Harness, ext: &Integrations, id: &str) {
    let set = doc! { "$set": { "mail.nextAt": DateTime::now(), "status": "connected" } };
    let coll = store::coll(&h.records.db);
    coll.update_one(doc! { "_id": id }, set).await.unwrap();
    mailbox::sweep(ext, &h.records).await.unwrap();
}

#[tokio::test]
async fn an_inbox_is_read_over_imap() {
    let mails: Mails = Arc::new(Mutex::new(vec![(1, 600, BARE)]));
    let (port, asked) = server(mails.clone()).await;
    let (ctx, _) = mock(vec![]).await;
    let (h, ext) = harness_with(ctx).await;
    let id = crate::routes_tests::add(&h, "smtp", "Shop mail", values(port, "p\"w")).await;
    run(&h, &ext, &id).await;
    assert!(
        asked.lock().unwrap().is_empty(),
        "the first run only starts"
    );

    let new = [(2, 0, ASHA), (3, 0, BARE), (4, 0, OWN)];
    mails.lock().unwrap().extend(new);
    run(&h, &ext, &id).await;
    run(&h, &ext, &id).await;
    let told = sent(&h, TOLD).await;
    let of = |from: &str| {
        let mut all = told.iter().map(|e| &e["data"]["values"]);
        all.find(|v| v["from"] == from).cloned().unwrap()
    };
    assert_eq!(told.len(), 2, "each once, not the old one and not its own");
    let asha = of("asha@x.example");
    assert_eq!(asha["mailbox"], "shop@acme.example");
    assert_eq!(
        (&asha["name"], &asha["subject"]),
        (&json!("Rao, Asha"), &json!("Café order"))
    );
    assert_eq!(asha["cc"], json!(["ravi@x.example"]));
    assert!(
        asha["text"].as_str().unwrap().contains("Where is"),
        "{asha}"
    );
    assert!(!asha["text"].as_str().unwrap().contains('<'), "{asha}");
    assert_eq!(asha["messageId"], "<m2@x.example>");
    assert_eq!(asha["threadId"], "<m0@acme.example>");
    assert_eq!(asha["inReplyTo"], "<m1@acme.example>");
    assert_eq!(asha["references"], "<m0@acme.example> <m1@acme.example>");
    assert_eq!(
        asha["attachments"],
        json!([{ "name": "photo.png", "type": "image/png", "size": 3 }])
    );
    assert_eq!(asha["automated"], false);
    let news = of("no-reply@x.example");
    assert_eq!(
        (&news["automated"], &news["threadId"]),
        (&json!(true), &Value::Null)
    );

    // Nothing in the mailbox is changed.
    let asked = asked.lock().unwrap().clone();
    let reads = [
        "LOGIN ",
        "EXAMINE INBOX",
        "UID SEARCH ",
        "UID FETCH ",
        "LOGOUT",
    ];
    assert!(
        asked.iter().all(|a| reads.iter().any(|r| a.starts_with(r))),
        "{asked:?}"
    );
    assert!(!asked.iter().any(|a| a.contains("BODY[")), "{asked:?}");
    h.drop().await;
}

#[tokio::test]
async fn a_refused_password_is_said_without_it() {
    let (port, _) = server(Mails::default()).await;
    let (ctx, _) = mock(vec![]).await;
    let (h, ext) = harness_with(ctx).await;
    let id = crate::routes_tests::add(&h, "smtp", "Shop mail", values(port, "wrong-one")).await;
    run(&h, &ext, &id).await;
    let (s, e) = h.post(&format!("{LIST}/{id}/mail"), json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let e = e.to_string();
    assert!(
        e.contains("refused the IMAP sign-in") && !e.contains("wrong-one"),
        "{e}"
    );
    h.drop().await;
}

#[tokio::test]
async fn what_reading_needs_is_said() {
    let (ctx, _) = mock(vec![]).await;
    let why = async |config: Value, password: &str| {
        let c = conn("smtp", config, json!({ "password": password }));
        crate::imap::Inbox::open(&ctx, &c).await.err().unwrap()
    };
    assert!(why(json!({}), "p").await.contains("IMAP host"));
    let host = json!({ "imap_host": "localhost", "username": "u" });
    assert!(why(host, "").await.contains("password"));
    let odd = json!({ "imap_host": "localhost", "imap_port": "x", "username": "u" });
    assert!(why(odd, "p").await.contains("number"));
    let closed = json!({ "imap_host": "localhost", "imap_port": "1", "username": "u" });
    assert!(why(closed, "p").await.contains("could not be reached"));
}
