//! The library end to end against MongoDB, and bringing files in from a small web server on this machine.

use super::import::{self, Wanted};
use crate::tests::{ORG, World, world_of};
use axum::http::{Method, StatusCode};
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x40\0\0\0\x20\x08\x06\0\0\0";

impl World {
    async fn file(&self, name: &str, folder: &str, tags: &[&str]) -> String {
        let path = format!("/api/o/{ORG}/files?module=media&field=file");
        let (s, f) = self.h.upload(&path, name, PNG, Some(&self.owner)).await;
        assert!(s.is_success(), "{f}");
        let body = json!({ "values": { "name": name, "kind": "photo", "file": f, "folder": folder, "tags": tags } });
        let (s, v) = self
            .call(&self.member, Method::POST, "/m/media", Some(body))
            .await;
        assert!(s.is_success(), "{v}");
        v["id"].as_str().unwrap().to_owned()
    }

    async fn library(&self, q: &str) -> Value {
        let path = format!("/media/library?{q}");
        self.ok(&self.member, Method::GET, &path, None).await
    }

    async fn tell(&self, what: &str, body: Value) -> Value {
        let path = format!("/media/{what}");
        self.ok(&self.member, Method::POST, &path, Some(body)).await
    }

    async fn not(&self, what: &str, body: Value, status: StatusCode) -> Value {
        let path = format!("/media/{what}");
        self.refused(&self.member, Method::POST, &path, Some(body), status)
            .await
    }
}

fn paths(v: &Value) -> Vec<(String, u64)> {
    let of = |f: &Value| {
        (
            f["path"].as_str().unwrap().to_owned(),
            f["files"].as_u64().unwrap(),
        )
    };
    v["folders"].as_array().unwrap().iter().map(of).collect()
}

fn names(v: &Value) -> Vec<&str> {
    let files = v["files"].as_array().unwrap().iter();
    files
        .map(|f| f["values"]["name"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn files_live_in_folders() {
    let w = world_of(false).await;
    let logo = w
        .file("logo.png", " Brand / Logos//", &["brand", "2027"])
        .await;
    let menu = w.file("menu.png", "", &["food"]).await;
    assert_eq!(w.values("media", &logo).await["folder"], "Brand/Logos");
    w.tell("folders", json!({ "path": "Brand/Empty" })).await;
    let v = w.library("folder=Brand/Logos").await;
    let all = [("Brand", 0), ("Brand/Empty", 0), ("Brand/Logos", 1)];
    assert_eq!(paths(&v), all.map(|(p, n)| (p.to_owned(), n)));
    assert_eq!(
        (names(&v), &v["all"], &v["top"]),
        (vec!["logo.png"], &json!(2), &json!(1))
    );
    assert_eq!(names(&w.library("").await), ["menu.png"]);
    for (q, n) in [
        ("everywhere=true", 2),
        ("everywhere=true&q=LOGO", 1),
        ("everywhere=true&q=2027", 1),
        ("everywhere=true&tag=food", 1),
        ("everywhere=true&kind=video", 0),
        ("everywhere=true&page=2", 2),
    ] {
        assert_eq!(w.library(q).await["total"], n, "{q}");
    }
    w.refused(
        &w.member,
        Method::GET,
        "/media/library?folder=Nope",
        None,
        GONE,
    )
    .await;

    // Names: there, not there twice, not too deep or long.
    let long = "x".repeat(61);
    for path in ["", "brand/EMPTY", "a/b/c/d/e/f", &long] {
        let v = w.not("folders", json!({ "path": path }), BAD).await;
        assert!(v["fields"]["path"].is_string(), "{path}: {v}");
    }
    // Renaming takes everything along; into itself it cannot go.
    for (from, path, status) in [
        ("Brand", "Brand/Old", BAD),
        ("Brand/Logos", "brand/empty", BAD),
        ("Nope", "Yes", GONE),
        ("", "Yes", GONE),
    ] {
        w.not(
            "folders/move",
            json!({ "from": from, "path": path }),
            status,
        )
        .await;
    }
    let moved = w
        .tell("folders/move", json!({ "from": "Brand", "path": "House" }))
        .await;
    assert_eq!(moved, json!({ "path": "House", "files": 1 }));
    let same = json!({ "from": "House", "path": "House" });
    assert_eq!(w.tell("folders/move", same).await["files"], 0);
    let v = w.library("").await;
    let all = [("House", 0), ("House/Empty", 0), ("House/Logos", 1)];
    assert_eq!(paths(&v), all.map(|(p, n)| (p.to_owned(), n)));
    let deep = json!({ "from": "House", "path": "a/b/c/d/e" });
    assert!(w.not("folders/move", deep, BAD).await["fields"]["path"].is_string());

    // Without a folder its files go one level up, and none is lost.
    let up = json!({ "path": "House/Logos" });
    assert_eq!(w.tell("folders/remove", up.clone()).await["files"], 1);
    w.not("folders/remove", up, GONE).await;
    assert_eq!(w.values("media", &logo).await["folder"], "House");
    w.tell("folders/remove", json!({ "path": "House" })).await;
    let v = w.library("").await;
    assert_eq!((paths(&v).len(), &v["total"]), (1, &json!(2)), "{v}");

    // Several files at once.
    let ids = json!([logo, menu]);
    let v = w
        .not("move", json!({ "ids": ids, "folder": "Nope" }), BAD)
        .await;
    assert!(v["fields"]["folder"].is_string());
    w.not("move", json!({ "ids": [] }), BAD).await;
    let to = json!({ "ids": ids, "folder": "Empty" });
    assert_eq!(w.tell("move", to).await["moved"], 2);
    assert_eq!(w.library("folder=Empty").await["total"], 2);
    assert_eq!(w.tell("move", json!({ "ids": ids })).await["moved"], 2);
    assert_eq!(w.tell("remove", json!({ "ids": ids })).await["deleted"], 2);
    w.not("remove", json!({ "ids": ids }), GONE).await;
    assert_eq!(w.library("everywhere=true").await["total"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_file_says_where_it_is_used() {
    let w = world_of(false).await;
    let logo = w.file("logo.png", "", &[]).await;
    let menu = w.file("menu.png", "", &[]).await;
    let post = json!({ "title": "Menu post", "network": "x", "text": "Hi", "status": "draft",
        "mediaUrl": format!("https://m.test/api/p/{ORG}/media/{menu}/{}/menu.png", "0".repeat(64)) });
    let post = w.seed("posts", post).await;
    w.seed(
        "posts",
        json!({ "title": "Other", "network": "x", "text": "Hi", "status": "draft", "mediaUrl": "https://m.test/a.png" }),
    )
    .await;
    let d = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/media/{menu}/detail"),
            None,
        )
        .await;
    assert_eq!((&d["width"], &d["height"]), (&json!(64), &json!(32)));
    assert_eq!(
        d["usedIn"],
        json!([{ "module": "posts", "id": post, "title": "Menu post", "status": "draft" }])
    );
    let v = w.library("").await;
    let used = |id: &str| {
        let files = v["files"].as_array().unwrap();
        files.iter().find(|f| f["id"] == id).unwrap()["used"].clone()
    };
    assert_eq!((used(&menu), used(&logo)), (json!(1), json!(0)));

    // A video is an address, everything else a file.
    for (values, field) in [
        (json!({ "name": "V", "kind": "video" }), "address"),
        (
            json!({ "name": "V", "kind": "video", "address": "http://v.test/a.mp4" }),
            "address",
        ),
        (json!({ "name": "P", "kind": "photo" }), "file"),
        (
            json!({ "name": "V", "kind": "video", "address": "https://v.test/a.mp4", "folder": "a/b/c/d/e/f" }),
            "folder",
        ),
    ] {
        let body = Some(json!({ "values": values }));
        let v = w
            .refused(&w.member, Method::POST, "/m/media", body, BAD)
            .await;
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let clip = w
        .seed(
            "media",
            json!({ "name": "V", "kind": "video", "address": "https://v.test/a.mp4" }),
        )
        .await;
    let path = format!("/media/{clip}/detail");
    let d = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(
        (&d["width"], &d["usedIn"]),
        (&Value::Null, &json!([])),
        "{d}"
    );

    // Another organization sees none of it.
    w.h.send(org_event("other", 1, "Other")).await;
    let eve = member_event("other", "eve@other.com", "owner", &["marketing"], 1);
    w.h.send(eve).await;
    let eve = sso("eve@other.com", false);
    let call = async |org: &str, path: &str| {
        let path = format!("/api/o/{org}{path}");
        w.h.call(Method::GET, &path, None, Some(&eve)).await
    };
    assert_eq!(call(ORG, "/media/library").await.0, StatusCode::FORBIDDEN);
    assert_eq!(call("other", &path).await.0, GONE);
    let (_, v) = call("other", "/media/library?everywhere=true").await;
    assert_eq!((&v["all"], &v["folders"]), (&json!(0), &json!([])));
    w.h.drop().await;
}

/// Answers one request with these bytes, and gives the address to ask for and where it really is.
pub async fn serve(name: &str, head: &str, body: Vec<u8>) -> (Url, SocketAddr) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    let head = format!("HTTP/1.1 {head}\r\nconnection: close\r\n\r\n");
    tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        let mut got = [0u8; 2048];
        let _ = s.read(&mut got).await;
        let _ = s.write_all(head.as_bytes()).await;
        let _ = s.write_all(&body).await;
        let _ = s.shutdown().await;
    });
    let url = format!("http://files.test:{}/{name}", at.port());
    (Url::parse(&url).unwrap(), at)
}

#[tokio::test]
async fn a_banner_becomes_a_post_and_a_link() {
    let w = world_of(false).await;
    let path = format!("/api/o/{ORG}/files?module=banners&field=image");
    let (s, f) = w.h.upload(&path, "sale.png", PNG, Some(&w.member)).await;
    assert!(s.is_success(), "{f}");
    let values = json!({ "name": "Sale", "size": "square", "style": "bold", "headline": "Sale", "status": "ready", "image": f });
    let id = w.seed("banners", values).await;
    let path = format!("/banners/{id}/detail");
    let d = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(d["usedIn"], json!([]));
    let url = d["address"].as_str().unwrap();
    let (s, h, _) = w.public(&url[url.find("/api/").unwrap()..], &[]).await;
    assert_eq!(
        (s, h["content-type"].to_str().unwrap()),
        (StatusCode::OK, "image/png")
    );
    // The signature of a banner opens no file of the library.
    let other = url[url.find("/api/").unwrap()..].replace("/banners/", "/media/");
    assert_eq!(w.public(&other, &[]).await.0, GONE);

    let post = json!({ "title": "Sale post", "network": "x", "text": "Hi", "status": "draft", "mediaUrl": url });
    w.seed("posts", post).await;
    let ask = json!({ "title": "May it go?", "kind": "banner", "status": "pending", "banner": id });
    w.seed("approvals", ask).await;
    let d = w.ok(&w.member, Method::GET, &path, None).await;
    let names: Vec<&Value> = d["usedIn"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| &u["title"])
        .collect();
    assert_eq!(names, [&json!("Sale post"), &json!("May it go?")]);

    let plain = json!({ "name": "New", "size": "square", "style": "bold", "headline": "New", "status": "draft" });
    let plain = w.seed("banners", plain).await;
    let mut mcp = w.h.mcp().await;
    let d = mcp
        .call("get_banner", json!({ "org": ORG, "id": plain }))
        .await
        .unwrap();
    assert_eq!(d["address"], Value::Null);
    // Nobody of another organization sees it.
    w.h.send(org_event("other", 1, "Other")).await;
    let eve = member_event("other", "eve@other.com", "owner", &["marketing"], 1);
    w.h.send(eve).await;
    let eve = sso("eve@other.com", false);
    let theirs = format!("/api/o/other/banners/{id}/detail");
    let (s, v) = w.h.call(Method::GET, &theirs, None, Some(&eve)).await;
    assert_eq!(s, GONE, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn files_come_in_from_the_web() {
    let w = world_of(false).await;
    let (u, at) = serve(
        "summer%20menu.png",
        "200 OK\r\ncontent-type: text/plain",
        PNG.to_vec(),
    )
    .await;
    let found = import::fetch(&u, &[at]).await.unwrap();
    let wanted = Wanted {
        folder: "Web / Food".into(),
        tags: vec!["menu".into()],
        alt_text: " A menu ".into(),
        kind: "background".into(),
        ..Wanted::default()
    };
    let r = import::keep(&w.h.records, ORG, &wanted, &u, found, "sam@acme.com")
        .await
        .unwrap();
    let v = &r["file"]["values"];
    assert_eq!(
        (&v["name"], &v["kind"], &v["folder"], &v["altText"]),
        (
            &json!("summer menu.png"),
            &json!("background"),
            &json!("Web/Food"),
            &json!("A menu")
        )
    );
    assert_eq!(
        (&v["cameFrom"], &v["file"]["mime"]),
        (&json!(u.as_str()), &json!("image/png")),
        "{v}"
    );

    let (u, at) = serve("clip.mp4", "200 OK\r\ncontent-type: video/mp4", vec![0; 10]).await;
    let found = import::fetch(&u, &[at]).await.unwrap();
    let none = Wanted {
        name: "Clip".into(),
        ..Wanted::default()
    };
    let r = import::keep(&w.h.records, ORG, &none, &u, found, "sam@acme.com")
        .await
        .unwrap();
    // A video is kept by its address, not as a file.
    let v = &r["file"]["values"];
    assert_eq!(
        (&v["name"], &v["kind"], &v["address"], &v["file"]),
        (
            &json!("Clip"),
            &json!("video"),
            &json!(u.as_str()),
            &Value::Null
        )
    );

    let (u, at) = serve("a.pdf", "200 OK", b"%PDF-1.4\n".to_vec()).await;
    let found = import::fetch(&u, &[at]).await.unwrap();
    let r = import::keep(&w.h.records, ORG, &none, &u, found, "sam@acme.com")
        .await
        .unwrap();
    assert_eq!(r["file"]["values"]["kind"], "document");

    for (head, body, says) in [
        (
            "302 Found\r\nlocation: http://127.0.0.1/",
            vec![],
            "leads somewhere else",
        ),
        ("404 Not Found", vec![], "answered 404"),
        ("200 OK", b"<html>".to_vec(), "no picture"),
        ("200 OK\r\ncontent-length: 99999999", vec![], "larger than"),
        ("200 OK", vec![0; 10 * 1024 * 1024 + 1], "larger than"),
    ] {
        let (u, at) = serve("x", head, body).await;
        let e = import::fetch(&u, &[at]).await.unwrap_err();
        let why = format!("{:?}", e.extra);
        assert!(why.contains(says), "{head}: {why}");
    }
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = closed.local_addr().unwrap();
    drop(closed);
    let u = Url::parse(&format!("http://files.test:{}/x", at.port())).unwrap();
    let e = import::fetch(&u, &[at]).await.unwrap_err();
    assert!(format!("{:?}", e.extra).contains("could not be reached"));

    // What is wrong with the form is said before anything is opened.
    for (body, field) in [
        (json!({ "url": "http://a.test/x.png" }), "url"),
        (json!({ "url": "https://127.0.0.1/x.png" }), "url"),
        (
            json!({ "url": "https://a.test/x.png", "folder": "a/b/c/d/e/f" }),
            "folder",
        ),
        (
            json!({ "url": "https://a.test/x.png", "name": "x".repeat(81) }),
            "name",
        ),
        (
            json!({ "url": "https://a.test/x.png", "kind": "car" }),
            "kind",
        ),
    ] {
        let v = w.not("import", body, BAD).await;
        assert!(v["fields"][field].is_string(), "{v}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn ai_clients_keep_the_library_tidy() {
    let w = world_of(false).await;
    let logo = w.file("logo.png", "", &[]).await;
    let mut mcp = w.h.mcp().await;
    for (tool, args, asks) in [
        ("make_media_folder", json!({ "path": "Brand" }), false),
        (
            "move_media_files",
            json!({ "ids": [logo], "folder": "Brand" }),
            false,
        ),
        (
            "move_media_folder",
            json!({ "from": "Brand", "path": "House" }),
            false,
        ),
        ("remove_media_folder", json!({ "path": "House" }), true),
    ] {
        let mut args = args;
        args["org"] = json!(ORG);
        args["reason"] = json!("The user asked for it");
        if asks {
            assert!(mcp.call(tool, args.clone()).await.is_err(), "{tool}");
            args["confirm"] = json!(true);
        }
        mcp.call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
    }
    let v = mcp
        .call("browse_media_library", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!((&v["total"], &v["folders"]), (&json!(1), &json!([])));
    let one = json!({ "org": ORG, "id": logo });
    assert_eq!(mcp.call("get_media_file", one).await.unwrap()["width"], 64);
    let local = json!({ "org": ORG, "url": "https://127.0.0.1/a.png", "reason": "Asked" });
    assert!(mcp.call("import_media", local).await.is_err());
    w.h.drop().await;
}
