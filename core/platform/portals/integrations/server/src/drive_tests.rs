//! Google Drive work for the portals against a local mock of the Drive API.

use crate::drive::{self, kind_of, query, scope, work};
use crate::mock_tests::{Reply, Seen, conn, mock, ok};
use crate::requests_in::allowed;
use crate::store::Conn;
use serde_json::{Value, json};

fn drive_conn(access: &str) -> Conn {
    conn(
        "google-drive",
        json!({ "access": access, "folder": "Brand" }),
        json!({ "access_token": "tok" }),
    )
}

async fn run(
    c: &mut Conn,
    replies: Vec<(&'static str, Reply)>,
    kind: &str,
    args: Value,
) -> (Result<Value, String>, Vec<Seen>) {
    let (ctx, seen) = mock(replies).await;
    let said = work(&ctx, c, kind, &args).await;
    let seen = seen.lock().unwrap().clone();
    (said, seen)
}

fn param(s: &Seen, key: &str) -> String {
    url::form_urlencoded::parse(s.query.as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

#[test]
fn only_marketing_asks_and_the_access_decides_the_scope() {
    for kind in drive::KINDS.iter().chain([&drive::SCAN]) {
        assert!(allowed("marketing", kind), "{kind}");
        assert!(!allowed("tech", kind) && !allowed("crm", kind), "{kind}");
        assert!(!allowed("uploads", kind), "{kind}");
        assert_eq!(crate::ops::slot_for(kind), Some("drive"));
    }
    assert!(crate::ops::changes("drive.share") && crate::ops::changes("drive.unshare"));
    assert!(!crate::ops::changes("drive.files"));
    assert_eq!(scope(&drive_conn("own")), None);
    assert_eq!(scope(&drive_conn("")), None);
    assert!(
        scope(&drive_conn("read"))
            .unwrap()
            .ends_with("drive.readonly")
    );
    assert!(
        scope(&drive_conn("manage"))
            .unwrap()
            .ends_with("/auth/drive")
    );
    let other = conn("s3", json!({ "access": "manage" }), json!({}));
    assert_eq!(scope(&other), None);
    let url = crate::oauth::authorize_url(&drive_conn("read"), "https://x.example/cb", "st", None);
    assert!(url.unwrap().contains("drive.readonly"));
}

#[test]
fn kinds_and_searches() {
    let kinds = [
        ("application/vnd.google-apps.folder", "folder"),
        ("application/pdf", "pdf"),
        ("image/png", "image"),
        ("video/mp4", "video"),
        ("audio/mpeg", "audio"),
        ("application/vnd.google-apps.document", "document"),
        ("text/plain", "document"),
        ("application/zip", "other"),
    ];
    for (mime, kind) in kinds {
        assert_eq!(kind_of(mime), kind);
    }
    let q = query(&json!({ "search": "Asha's", "kind": "image", "folder": "f_1-x" })).unwrap();
    assert_eq!(
        q,
        r"trashed = false and name contains 'Asha\'s' and mimeType contains 'image/' and 'f_1-x' in parents"
    );
    assert!(
        query(&json!({ "kind": "pdf" }))
            .unwrap()
            .ends_with("'application/pdf'")
    );
    assert!(
        query(&json!({ "kind": "folder" }))
            .unwrap()
            .contains("folder'")
    );
    assert_eq!(query(&json!({ "kind": "any" })).unwrap(), "trashed = false");
    assert!(query(&json!({ "kind": "zip" })).is_err());
    assert!(query(&json!({ "folder": "a' or '1" })).is_err());
    assert!(query(&json!({ "search": "x".repeat(201) })).is_err());
}

#[tokio::test]
async fn status_files_drives_and_permissions() {
    let mut c = drive_conn("read");
    let about = ok(json!({
        "user": { "displayName": "Asha", "emailAddress": "asha@x.example" },
        "storageQuota": { "limit": "100", "usage": "40", "usageInDrive": "30", "usageInDriveTrash": "5" },
    }));
    let (s, seen) = run(
        &mut c,
        vec![("/drive/v3/about", about)],
        "drive.status",
        json!({}),
    )
    .await;
    let s = s.unwrap();
    assert_eq!(seen[0].auth, "Bearer tok");
    assert_eq!(
        (s["email"].as_str(), s["access"].as_str()),
        (Some("asha@x.example"), Some("read"))
    );
    assert_eq!(
        (s["canBrowse"].as_bool(), s["canShare"].as_bool()),
        (Some(true), Some(false))
    );
    assert_eq!(
        s["storage"],
        json!({ "limit": 100, "usage": 40, "drive": 30, "trash": 5 })
    );
    assert_eq!(s["folder"], "Brand");

    let files = ok(
        json!({ "nextPageToken": "p2", "incompleteSearch": true, "files": [
        { "id": "f1", "name": "Logo.png", "mimeType": "image/png", "size": "2048", "owners": [{ "displayName": "Asha" }, { "emailAddress": "o@x.example" }],
          "webViewLink": "https://drive.example/f1", "shared": true, "capabilities": { "canShare": true },
          "imageMediaMetadata": { "width": 640, "height": 480 } },
        { "id": "f2", "name": "Clip.mp4", "mimeType": "video/mp4", "videoMediaMetadata": { "width": 1080, "height": 1920, "durationMillis": "15000" } },
    ] }),
    );
    let args = json!({ "search": "lo", "kind": "image", "pageToken": "p1", "drive": "d1", "pageSize": 500 });
    let (f, seen) = run(
        &mut c,
        vec![("/drive/v3/files", files)],
        "drive.files",
        args,
    )
    .await;
    let f = f.unwrap();
    assert_eq!(
        (f["nextPageToken"].as_str(), f["incomplete"].as_bool()),
        (Some("p2"), Some(true))
    );
    let one = &f["files"][0];
    assert_eq!(
        (
            one["kind"].as_str(),
            one["size"].as_i64(),
            one["width"].as_i64()
        ),
        (Some("image"), Some(2048), Some(640))
    );
    assert_eq!(one["owners"], json!(["Asha", "o@x.example"]));
    assert_eq!(
        (one["shared"].as_bool(), one["canShare"].as_bool()),
        (Some(true), Some(true))
    );
    let two = &f["files"][1];
    assert_eq!(
        (
            two["durationMs"].as_i64(),
            two["height"].as_i64(),
            two["shared"].as_bool()
        ),
        (Some(15000), Some(1920), Some(false))
    );
    assert_eq!(
        (
            param(&seen[0], "pageSize").as_str(),
            param(&seen[0], "pageToken").as_str()
        ),
        ("100", "p1")
    );
    assert_eq!(
        (
            param(&seen[0], "corpora").as_str(),
            param(&seen[0], "driveId").as_str()
        ),
        ("drive", "d1")
    );
    let bad = run(&mut c, vec![], "drive.files", json!({ "drive": "../x" }))
        .await
        .0;
    assert!(bad.is_err());

    let drives = ok(json!({ "drives": [{ "id": "d1", "name": "Brand", "kind": "drive#drive" }] }));
    let (d, _) = run(
        &mut c,
        vec![("/drive/v3/drives", drives)],
        "drive.drives",
        json!({}),
    )
    .await;
    assert_eq!(
        d.unwrap(),
        json!({ "drives": [{ "id": "d1", "name": "Brand" }] })
    );

    let perms = ok(
        json!({ "permissions": [{ "id": "p1", "type": "user", "role": "writer", "emailAddress": "b@x.example", "displayName": "Bo" }] }),
    );
    let (p, _) = run(
        &mut c,
        vec![("/drive/v3/files/f1/permissions", perms)],
        "drive.permissions",
        json!({ "file": "f1" }),
    )
    .await;
    let p = p.unwrap();
    assert_eq!(p["permissions"][0]["email"], "b@x.example");
    assert_eq!(p["permissions"][0]["name"], "Bo");
    assert!(
        run(&mut c, vec![], "drive.permissions", json!({}))
            .await
            .0
            .is_err()
    );

    // Drive says why it refuses.
    let denied = (
        403,
        json!({ "error": { "message": "Insufficient permission" } }),
        vec![],
    );
    let (e, _) = run(
        &mut c,
        vec![("/drive/v3/drives", denied)],
        "drive.drives",
        json!({}),
    )
    .await;
    assert!(e.unwrap_err().contains("Insufficient permission"));
    assert!(
        run(&mut c, vec![], "drive.nothing", json!({}))
            .await
            .0
            .is_err()
    );
    let mut s3 = conn("s3", json!({}), json!({}));
    assert!(
        run(&mut s3, vec![], "drive.status", json!({}))
            .await
            .0
            .unwrap_err()
            .contains("Google Drive")
    );
    let mut unauthorized = conn("google-drive", json!({}), json!({}));
    assert!(
        run(&mut unauthorized, vec![], "drive.status", json!({}))
            .await
            .0
            .is_err()
    );
}

#[tokio::test]
async fn sharing_and_unsharing() {
    let mut c = drive_conn("manage");
    let made =
        ok(json!({ "id": "p9", "type": "user", "role": "reader", "emailAddress": "b@x.example" }));
    const PERMS: &str = "/drive/v3/files/f1/permissions";
    let args = json!({ "file": "f1", "type": "user", "role": "reader", "email": "b@x.example", "notify": true });
    let (s, seen) = run(&mut c, vec![(PERMS, made.clone())], "drive.share", args).await;
    assert_eq!(s.unwrap()["permission"]["id"], "p9");
    assert_eq!(seen[0].method, "POST");
    assert_eq!(
        seen[0].json(),
        json!({ "type": "user", "role": "reader", "emailAddress": "b@x.example" })
    );
    assert_eq!(param(&seen[0], "sendNotificationEmail"), "true");
    let args = json!({ "file": "f1", "type": "domain", "role": "commenter", "domain": "X.example", "notify": true });
    let (_, seen) = run(&mut c, vec![(PERMS, made.clone())], "drive.share", args).await;
    assert_eq!(seen[0].json()["domain"], "x.example");
    assert_eq!(param(&seen[0], "sendNotificationEmail"), "false");
    let args = json!({ "file": "f1", "type": "anyone", "role": "reader" });
    let (_, seen) = run(&mut c, vec![(PERMS, made)], "drive.share", args).await;
    assert_eq!(
        seen[0].json(),
        json!({ "type": "anyone", "role": "reader" })
    );
    let refused = [
        json!({ "file": "f1", "type": "user", "role": "owner", "email": "b@x.example" }),
        json!({ "file": "f1", "type": "user", "role": "reader", "email": "nobody" }),
        json!({ "file": "f1", "type": "domain", "role": "reader", "domain": "not a domain" }),
        json!({ "file": "f1", "type": "everyone", "role": "reader" }),
        json!({ "type": "anyone", "role": "reader" }),
    ];
    for args in refused {
        assert!(
            run(&mut c, vec![], "drive.share", args.clone())
                .await
                .0
                .is_err(),
            "{args}"
        );
    }
    let gone = (204, Value::Null, vec![]);
    let (u, seen) = run(
        &mut c,
        vec![("/drive/v3/files/f1/permissions/p9", gone)],
        "drive.unshare",
        json!({ "file": "f1", "permission": "p9" }),
    )
    .await;
    assert_eq!(u.unwrap()["removed"], true);
    assert_eq!(seen[0].method, "DELETE");
    assert!(
        run(&mut c, vec![], "drive.unshare", json!({ "file": "f1" }))
            .await
            .0
            .is_err()
    );
}

#[tokio::test]
async fn a_file_comes_back_inside_the_answer() {
    use base64::Engine;
    let mut c = drive_conn("read");
    const ONE: &str = "/drive/v3/files/f1";
    let about = |mime: &str, size: &str| {
        ok(json!({ "id": "f1", "name": "Logo.png", "mimeType": mime, "size": size }))
    };
    // The same path answers the facts and the bytes; the bytes are text with a type of their own here.
    let (ctx, seen) = mock(vec![(ONE, about("image/png", "5"))]).await;
    let f = work(&ctx, &mut c, "drive.fetch", &json!({ "file": "f1" }))
        .await
        .unwrap();
    let data = base64::engine::general_purpose::STANDARD
        .decode(f["file"]["data"].as_str().unwrap())
        .unwrap();
    assert!(!data.is_empty());
    assert_eq!(
        (f["file"]["mime"].as_str(), f["file"]["name"].as_str()),
        (Some("image/png"), Some("Logo.png"))
    );
    let seen = seen.lock().unwrap().clone();
    assert_eq!(param(&seen[1], "alt"), "media");
    let refused = [
        (
            about("application/vnd.google-apps.document", "5"),
            "not a picture",
        ),
        (about("image/png", "9000000"), "larger than 8 MB"),
        (
            (
                404,
                json!({ "error": { "message": "File not found" } }),
                vec![],
            ),
            "File not found",
        ),
    ];
    for (reply, why) in refused {
        let (e, _) = run(
            &mut c,
            vec![(ONE, reply)],
            "drive.fetch",
            json!({ "file": "f1" }),
        )
        .await;
        assert!(e.unwrap_err().contains(why), "{why}");
    }
}

#[tokio::test]
async fn a_count_by_kind_with_the_copies() {
    let mut c = drive_conn("read");
    let files = ok(json!({ "files": [
        { "id": "a", "name": "Logo.png", "mimeType": "image/png", "size": "100", "md5Checksum": "m1", "webViewLink": "https://d/a" },
        { "id": "b", "name": "Logo copy.png", "mimeType": "image/png", "size": "100", "md5Checksum": "m1" },
        { "id": "c", "name": "Clip.mp4", "mimeType": "video/mp4", "size": "1000", "md5Checksum": "m2" },
        { "id": "d", "name": "Folder", "mimeType": "application/vnd.google-apps.folder" },
    ] }));
    let (s, seen) = run(
        &mut c,
        vec![("/drive/v3/files", files)],
        drive::SCAN,
        json!({ "folder": "f1" }),
    )
    .await;
    let s = s.unwrap();
    assert_eq!(
        (
            s["files"].as_i64(),
            s["totalBytes"].as_i64(),
            s["truncated"].as_bool()
        ),
        (Some(4), Some(1200), Some(false))
    );
    assert!(
        s["byKind"]
            .as_array()
            .unwrap()
            .contains(&json!({ "kind": "image", "count": 2, "bytes": 200 }))
    );
    let groups = s["duplicates"]["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(
        (
            groups[0]["wasted"].as_i64(),
            s["duplicates"]["wastedBytes"].as_i64()
        ),
        (Some(100), Some(100))
    );
    assert!(param(&seen[0], "q").contains("'f1' in parents"));
    // A Drive with more pages than are read says so.
    let endless = ok(json!({ "nextPageToken": "more", "files": [] }));
    let (s, seen) = run(
        &mut c,
        vec![("/drive/v3/files", endless)],
        drive::SCAN,
        json!({}),
    )
    .await;
    assert_eq!(s.unwrap()["truncated"], true);
    assert_eq!(seen.len(), 5);
    assert_eq!(param(&seen[4], "pageToken"), "more");
}

#[tokio::test]
async fn a_file_of_uploads_is_copied_into_a_folder() {
    use portal_engine::config::portal_url;
    const FILES: &str = "/drive/v3/files";
    const SESSION: &str = "https://www.googleapis.com/upload/session/s1";
    assert!(allowed("uploads", drive::STORE) && !allowed("marketing", drive::STORE));
    assert!(crate::ops::changes(drive::STORE));
    let from = format!("{}/api/drive-copies/pass1", portal_url("uploads"));
    let film = || crate::mock_tests::text(200, "the film", "video/mp4");
    let found = || ok(json!({ "files": [{ "id": "dir1" }] }));
    let open = |location: &'static str| (200, json!({}), vec![("location", location)]);
    let args = json!({ "url": from, "name": "Reel.mp4", "folder": "Videos" });
    let mut c = drive_conn("own");
    let replies = vec![
        ("/api/drive-copies/pass1", film()),
        (FILES, found()),
        ("/upload/drive/v3/files", open(SESSION)),
        (
            "/upload/session/s1",
            ok(json!({ "id": "f9", "webViewLink": "https://drive.google.com/f9" })),
        ),
    ];
    let (s, seen) = run(&mut c, replies, drive::STORE, args.clone()).await;
    assert_eq!(
        s.unwrap(),
        json!({ "file": "f9", "link": "https://drive.google.com/f9", "size": 8 })
    );
    let at = |path: &str| seen.iter().filter(|s| s.path == path).collect::<Vec<_>>();
    assert!(
        at("/api/drive-copies/pass1")[0].auth.is_empty(),
        "Uploads never gets the Drive's token"
    );
    assert_eq!(at(FILES).len(), 2, "the connection's folder, then Videos");
    assert!(param(at(FILES)[1], "q").contains("'dir1' in parents"));
    let start = at("/upload/drive/v3/files")[0];
    assert_eq!(param(start, "uploadType"), "resumable");
    assert_eq!(
        start.json(),
        json!({ "name": "Reel.mp4", "parents": ["dir1"] })
    );
    let put = at("/upload/session/s1")[0];
    assert_eq!(
        (put.method.as_str(), put.body.as_str()),
        ("PUT", "the film")
    );
    assert_eq!(put.header("content-type"), "video/mp4");

    for (url, name, why) in [
        (
            "https://example.com/a.mp4",
            "a.mp4",
            "Only files of Uploads",
        ),
        (
            "https://uploads.dashapp.cloud.example.com/a",
            "a.mp4",
            "Only files of Uploads",
        ),
        (from.as_str(), "", "a name"),
    ] {
        let args = json!({ "url": url, "name": name });
        let (e, seen) = run(&mut c, vec![], drive::STORE, args).await;
        assert!(e.unwrap_err().contains(why), "{why}");
        assert!(seen.is_empty());
    }
    let (e, _) = run(&mut c, vec![], drive::STORE, args.clone()).await;
    assert!(e.unwrap_err().contains("Uploads: 404"));
    let astray = vec![
        ("/api/drive-copies/pass1", film()),
        (FILES, found()),
        ("/upload/drive/v3/files", open("https://example.com/s1")),
    ];
    let (e, _) = run(&mut c, astray, drive::STORE, args).await;
    assert!(e.unwrap_err().contains("did not open an upload"));
}
