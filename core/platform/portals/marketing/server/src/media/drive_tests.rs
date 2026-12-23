//! The Google Drive pages against MongoDB, with Integrations answered the way it would.

use super::drive::{self, LINE, Share, check_share};
use crate::tests::{ORG, World, world_of};
use axum::http::{Method, StatusCode};
use portal_engine::asks::serve;
use serde_json::{Value, json};

/// The first bytes of a PNG, in base64.
const PNG: &str = "iVBORw0KGgoAAAAN";

/// What a connected Drive with the access `read` says.
fn drive_says(values: &Value) -> Result<Value, String> {
    let args = &values["args"];
    match values["kind"].as_str().unwrap() {
        "drive.status" => Ok(json!({
            "email": "brand@acme.example", "access": "read", "canBrowse": true, "canShare": false, "folder": "DashApp",
            "storage": { "limit": 100, "usage": 95, "drive": 80, "trash": 5 },
        })),
        "drive.files" => Ok(
            json!({ "files": [{ "id": "f1", "name": "Logo.png", "kind": "image" }],
            "nextPageToken": "", "incomplete": false, "asked": args }),
        ),
        "drive.drives" => Ok(json!({ "drives": [{ "id": "d1", "name": "Brand" }] })),
        "drive.permissions" => Ok(json!({ "file": args["file"], "permissions": [] })),
        "drive.share" => Ok(json!({ "file": args["file"], "permission": { "id": "p1" } })),
        "drive.unshare" => Ok(json!({ "removed": true })),
        "drive.scan" => Ok(json!({ "files": 3, "totalBytes": 30, "folder": args["folder"] })),
        "drive.fetch" => {
            let (name, mime) = match args["file"].as_str().unwrap() {
                "f1" => ("Logo.png", "image/png"),
                "v1" => ("Clip.mp4", "video/mp4"),
                _ => return Err("File not found".into()),
            };
            Ok(json!({ "file": { "name": name, "mime": mime, "size": 12, "data": PNG } }))
        }
        _ => Err("unknown".into()),
    }
}

impl World {
    async fn drive(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value, Vec<Value>) {
        let work = self.call(who, method, path, body);
        let ((status, v), asked) = serve(&LINE, &self.h, ORG, work, drive_says).await;
        (status, v, asked)
    }
}

#[tokio::test]
async fn members_browse_and_take_files_into_the_library() {
    let w = world_of(true).await;
    let (s, v, asked) = w.drive(&w.member, Method::GET, "/drive/status", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["connected"].as_bool(), v["percentUsed"].as_i64()),
        (Some(true), Some(95))
    );
    let checks = v["checks"].as_array().unwrap();
    let ok: Vec<bool> = checks.iter().map(|c| c["ok"].as_bool().unwrap()).collect();
    assert_eq!(ok, [true, true, false, false]);
    assert_eq!(asked[0]["kind"], "drive.status");

    let path = "/drive/files?search=Logo&kind=image&folder=x1&drive=d1&pageToken=p2";
    let (_, v, _) = w.drive(&w.member, Method::GET, path, None).await;
    assert_eq!(v["files"][0]["id"], "f1");
    assert_eq!(
        v["asked"],
        json!({ "search": "Logo", "kind": "image", "folder": "x1", "drive": "d1", "pageToken": "p2", "pageSize": 50 })
    );
    let (_, v, _) = w.drive(&w.member, Method::GET, "/drive/drives", None).await;
    assert_eq!(v["drives"][0]["name"], "Brand");
    let (_, v, _) = w
        .drive(&w.member, Method::GET, "/drive/files/f1/permissions", None)
        .await;
    assert_eq!(v["file"], "f1");

    let take = json!({ "files": ["f1", "v1", "gone", "bad id!"], "folder": "Brand/Logos", "kind": "logo", "tags": ["drive"] });
    let (s, v, _) = w
        .drive(&w.member, Method::POST, "/drive/import", Some(take))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["took"], 1);
    let files = v["files"].as_array().unwrap();
    assert_eq!(
        (files[0]["ok"].as_bool(), files[0]["name"].as_str()),
        (Some(true), Some("Logo.png"))
    );
    assert!(
        files[1]["error"]
            .as_str()
            .unwrap()
            .contains("Keep videos by a public address")
    );
    assert!(
        files[2]["error"]
            .as_str()
            .unwrap()
            .contains("File not found")
    );
    assert!(
        files[3]["error"]
            .as_str()
            .unwrap()
            .contains("not a file of the Drive")
    );
    let made = w.values("media", files[0]["media"].as_str().unwrap()).await;
    assert_eq!(
        (made["kind"].as_str(), made["folder"].as_str()),
        (Some("logo"), Some("Brand/Logos"))
    );
    assert_eq!(made["cameFrom"], "https://drive.google.com/file/d/f1/view");

    for (body, field) in [
        (json!({ "files": [] }), "files"),
        (
            json!({ "files": ["f1"], "folder": "a/b/c/d/e/f" }),
            "folder",
        ),
        (json!({ "files": ["f1"], "kind": "poster" }), "kind"),
    ] {
        let (s, v) = w
            .call(&w.member, Method::POST, "/drive/import", Some(body))
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(
            v["fields"][field].is_string() || v.to_string().contains(field),
            "{v}"
        );
    }
}

#[tokio::test]
async fn only_owners_and_admins_share_and_count() {
    let w = world_of(true).await;
    let share =
        json!({ "type": "user", "role": "reader", "email": "bo@x.example", "notify": true });
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/drive/files/f1/permissions",
            Some(share.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            "/drive/files/f1/permissions/p1",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(&w.member, Method::POST, "/drive/scan", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (s, v, asked) = w
        .drive(
            &w.owner,
            Method::POST,
            "/drive/files/f1/permissions",
            Some(share),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        asked[0]["args"],
        json!({ "file": "f1", "type": "user", "role": "reader", "email": "bo@x.example", "domain": "", "notify": true })
    );
    let (_, v, _) = w
        .drive(
            &w.owner,
            Method::DELETE,
            "/drive/files/f1/permissions/p1",
            None,
        )
        .await;
    assert_eq!(v["removed"], true);
    let (_, v, _) = w
        .drive(
            &w.owner,
            Method::POST,
            "/drive/scan",
            Some(json!({ "folder": "x1" })),
        )
        .await;
    assert_eq!(
        (v["files"].as_i64(), v["folder"].as_str()),
        (Some(3), Some("x1"))
    );
    let bad = json!({ "type": "user", "role": "owner", "email": "nobody" });
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            "/drive/files/f1/permissions",
            Some(bad),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
}

#[test]
fn shares_are_checked_before_they_leave() {
    let ok = |to: &str, email: &str, domain: &str| {
        let s = Share {
            to: to.into(),
            role: "reader".into(),
            email: email.into(),
            domain: domain.into(),
            notify: false,
        };
        check_share(&s).is_ok()
    };
    assert!(ok("user", "a@x.example", ""));
    assert!(ok("group", "team@x.example", ""));
    assert!(ok("domain", "", "x.example"));
    assert!(ok("anyone", "", ""));
    assert!(!ok("user", "", ""));
    assert!(!ok("domain", "", "nope"));
    assert!(!ok("world", "", ""));
    let wrong_role = Share {
        to: "anyone".into(),
        role: "owner".into(),
        ..Share::default()
    };
    assert!(check_share(&wrong_role).is_err());
}

#[tokio::test]
async fn without_a_connection_the_status_says_so_and_tools_exist() {
    let w = world_of(true).await;
    let work = w.call(&w.member, Method::GET, "/drive/status", None);
    let ((s, v), _) = serve(&LINE, &w.h, ORG, work, |_| {
        Err("No Google Drive is connected: add one in Integrations.".into())
    })
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["connected"], false);
    assert!(
        v["checks"][0]["text"]
            .as_str()
            .unwrap()
            .contains("No Google Drive")
    );
    let names: Vec<String> = drive::tools().iter().map(|t| t.name.clone()).collect();
    for n in [
        "drive_status",
        "browse_drive",
        "import_from_drive",
        "share_drive_file",
        "count_drive",
    ] {
        assert!(names.contains(&n.to_owned()), "{n}");
    }
    // Answers about other things are not the Drive's.
    let ev = portal_engine::events::Envelope::new(
        "uploads.files.created",
        "uploads",
        ORG,
        "u",
        0,
        json!({}),
    );
    assert!(!drive::on_event(&w.h.records, &ev).await.unwrap());
    assert_eq!(drive::bindings()[0], portal_engine::asks::HEARD);
}
