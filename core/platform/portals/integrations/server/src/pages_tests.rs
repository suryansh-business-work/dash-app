//! Choosing the Page a connection posts as, and a company Page at LinkedIn, against a local mock of the networks.

use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{Replies, Reply, Seen, answer, conn, mock, mock_live, ok};
use crate::oauth::{authorize_url, complete};
use crate::ops_tests::{answered, please};
use crate::pages::{CHOOSE, LIST, author};
use crate::requests_in::allowed;
use crate::routes_tests::add;
use crate::social_sync_tests::ask;
use crate::store::{self, Conn};
use crate::{Integrations, social_sync};
use mongodb::bson::{DateTime, doc};
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const ACLS: &str = "/rest/organizationAcls";
const POST: &str = "urn:li:share:5";

fn acls(roles: &[(&str, &str)]) -> Reply {
    let all: Vec<Value> = roles
        .iter()
        .map(|(id, role)| json!({ "organization": format!("urn:li:organization:{id}"), "role": role, "state": "APPROVED" }))
        .collect();
    ok(json!({ "elements": all }))
}

fn company(name: &str) -> Reply {
    ok(json!({ "localizedName": name, "vanityName": name.to_lowercase() }))
}

fn linkedin() -> Vec<(&'static str, Reply)> {
    let roles = [
        ("7", "ADMINISTRATOR"),
        ("8", "CONTENT_ADMINISTRATOR"),
        ("6", "ANALYST"),
        ("7", "CONTENT_ADMINISTRATOR"),
    ];
    vec![
        (ACLS, acls(&roles)),
        ("/rest/organizations/7", company("Acme")),
        ("/rest/organizations/8", company("Bakery")),
    ]
}

fn member_of(post_as: &str) -> Conn {
    conn(
        "linkedin",
        json!({ "client_id": "cid", "post_as": post_as, "linkedin_version": "202611" }),
        json!({ "client_secret": "cs" }),
    )
}

#[test]
fn a_page_asks_for_other_permissions_than_a_member() {
    let ask = |c: &Conn| authorize_url(c, "https://x.example/cb", "st", None).unwrap();
    let member = ask(&member_of("member"));
    assert!(
        member.contains("w_member_social") && !member.contains("organization"),
        "{member}"
    );
    let mut c = member_of("page");
    let page = ask(&c);
    assert!(
        page.contains("w_organization_social") && !page.contains("openid"),
        "{page}"
    );
    assert!(!page.contains("r_organization_social"), "{page}");
    c.config.insert("read_social".into(), json!("yes"));
    c.config.insert("manage_posts".into(), json!("yes"));
    let all = ask(&c);
    assert!(
        all.contains("r_organization_social_feed") && all.contains("w_organization_social_feed"),
        "{all}"
    );
    for kind in [LIST, CHOOSE] {
        assert!(allowed("marketing", kind) && !allowed("crm", kind));
    }
    assert!(crate::ops::changes(CHOOSE) && !crate::ops::changes(LIST));
}

#[tokio::test]
async fn signing_in_settles_on_a_page() {
    let token = ok(json!({ "access_token": "tok" }));
    let mut replies = linkedin();
    replies.push(("/oauth/v2/accessToken", token));
    let (ctx, seen) = mock(replies).await;
    let mut c = member_of("page");
    complete(&ctx, &mut c, "code", "https://x.example/cb", None)
        .await
        .unwrap();
    assert_eq!(
        (c.account("id"), c.account("name"), author(&c)),
        ("7".into(), "Acme".into(), "urn:li:organization:7".into())
    );
    assert_eq!(seen.lock().unwrap()[1].header("linkedin-version"), "202611");
    c.config.insert("page_id".into(), json!("8"));
    complete(&ctx, &mut c, "code", "https://x.example/cb", None)
        .await
        .unwrap();
    assert_eq!(c.account("name"), "Bakery");
    c.config.insert("page_id".into(), json!("6"));
    let why = complete(&ctx, &mut c, "code", "https://x.example/cb", None)
        .await
        .unwrap_err();
    assert_eq!(
        why,
        "No LinkedIn Page you can post to was shared with the app."
    );
    let said = crate::adapters::test(&ctx, &mut c).await.unwrap();
    assert_eq!(said, "Connected as Bakery.");
}

type World = (Harness, Arc<Integrations>, Arc<Mutex<Vec<Seen>>>, Replies);

async fn world(replies: Vec<(&'static str, Reply)>) -> World {
    let (ctx, seen, replies) = mock_live(replies).await;
    let (h, ext) = harness_with(ctx).await;
    (h, ext, seen, replies)
}

async fn signed_in(
    h: &Harness,
    ext: &Integrations,
    provider: &str,
    values: Value,
    account: Value,
) -> String {
    let id = add(h, provider, "Social", values).await;
    let coll = store::coll(&h.records.db);
    let d = coll.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
    let mut c = store::open(&ext.vault, &d).unwrap();
    c.secrets.insert("access_token".into(), json!("tok-secret"));
    c.account = account.as_object().unwrap().clone();
    store::save_secrets(&h.records.db, &ext.vault, &c)
        .await
        .unwrap();
    let set = doc! { "$set": { "status": "connected", "social.since": DateTime::now() } };
    coll.update_one(doc! { "_id": &id }, set).await.unwrap();
    id
}

async fn opened(h: &Harness, ext: &Integrations, id: &str) -> (Conn, bool) {
    let d = store::coll(&h.records.db)
        .find_one(doc! { "_id": id })
        .await
        .unwrap()
        .unwrap();
    let since = d
        .get_document("social")
        .is_ok_and(|s| s.contains_key("since"));
    (store::open(&ext.vault, &d).unwrap(), since)
}

#[tokio::test]
async fn marketing_and_people_choose_the_page() {
    let page = |id: &str, tasks: Value| json!({ "id": id, "name": format!("Page {id}"), "access_token": format!("page-token-{id}"), "tasks": tasks });
    let shared = json!({ "data": [page("1", json!(["CREATE_CONTENT"])), page("2", json!(["CREATE_CONTENT"])), page("3", json!(["ANALYZE"]))] });
    let (h, ext, _, _) = world(vec![("/v27.0/me/accounts", ok(shared))]).await;
    let keys = json!({ "client_id": "c", "client_secret": "shh" });
    let id = signed_in(
        &h,
        &ext,
        "facebook",
        keys.clone(),
        json!({ "id": "1", "name": "Page 1" }),
    )
    .await;
    let ask_for = async |n: &str, kind: &str, args: Value, on: &str| {
        h.send(please("marketing", n, "demo", kind, &args, on))
            .await;
        answered(&h, "marketing", "demo", n).await
    };
    let v = ask_for("q1", LIST, json!({}), &id).await;
    assert_eq!(
        v["data"]["pages"],
        json!([{ "id": "1", "name": "Page 1", "chosen": true }, { "id": "2", "name": "Page 2", "chosen": false }])
    );
    assert!(!v.to_string().contains("page-token"), "{v}");
    let v = ask_for("q2", CHOOSE, json!({ "page": "2" }), &id).await;
    assert_eq!(v["data"], json!({ "id": "2", "name": "Page 2" }), "{v}");
    let (c, since) = opened(&h, &ext, &id).await;
    assert_eq!(
        (c.secret("page_token"), c.cfg("page_id"), since),
        ("page-token-2".into(), "2".into(), false)
    );
    let v = ask_for("q3", CHOOSE, json!({ "page": "3" }), &id).await;
    assert!(
        v["error"].as_str().unwrap().contains("may not post on it"),
        "{v}"
    );
    for (n, on) in [("q4", ""), ("q5", "nothing")] {
        let v = ask_for(n, LIST, json!({}), on).await;
        assert!(
            v["error"]
                .as_str()
                .unwrap()
                .contains("Name a Facebook or LinkedIn"),
            "{v}"
        );
    }
    let member = signed_in(&h, &ext, "linkedin", keys, json!({ "id": "9" })).await;
    let (s, v) = h
        .post(
            &format!("/api/o/demo/connections/{member}/run"),
            json!({ "kind": LIST }),
        )
        .await;
    assert_eq!(s, 400, "{v}");
    assert!(v.to_string().contains("LinkedIn has no Pages"), "{v}");
    h.drop().await;
}

#[tokio::test]
async fn marketing_looks_at_a_video_closely() {
    let columns = json!([{ "name": "country" }, { "name": "likes" }]);
    let report = json!({ "columnHeaders": columns, "rows": [["IN", 12]] });
    let (h, ext, _, _) = world(vec![("/v2/reports", ok(report))]).await;
    let keys = json!({ "client_id": "c", "client_secret": "shh" });
    let me = json!({ "id": "UC1", "name": "Acme" });
    let id = signed_in(&h, &ext, "youtube", keys.clone(), me).await;
    let ask_for = async |n: &str, args: Value, on: &str| {
        let kind = crate::social_insights::KIND;
        h.send(please("marketing", n, "demo", kind, &args, on))
            .await;
        answered(&h, "marketing", "demo", n).await
    };
    let v = ask_for("i1", json!({ "post": "v1" }), &id).await;
    let first = &v["data"]["countries"][0];
    assert_eq!(
        (&first["name"], &first["likes"]),
        (&json!("IN"), &json!(12)),
        "{v}"
    );
    let v = ask_for("i2", json!({ "post": "v1;other==2" }), &id).await;
    assert!(v["error"].as_str().unwrap().contains("Name the post"));
    let v = ask_for("i3", json!({ "post": "v1" }), "nothing").await;
    assert!(v["error"].as_str().unwrap().contains("Name a YouTube"));
    assert!(allowed("marketing", crate::social_insights::KIND));
    h.drop().await;
}

fn page_world() -> Vec<(&'static str, Reply)> {
    let now = DateTime::now().timestamp_millis();
    let comment = |n: u32, actor: &str, text: &str| {
        json!({ "id": n.to_string(), "commentUrn": format!("urn:li:comment:({POST},{n})"),
        "actor": actor, "created": { "time": now - 60_000 }, "message": { "text": text } })
    };
    let mut all = linkedin();
    all.extend([
        ("/rest/networkSizes/urn%3Ali%3Aorganization%3A7", ok(json!({ "firstDegreeSize": 321 }))),
        ("/rest/posts", ok(json!({ "elements": [
            { "id": POST, "commentary": "We are open", "publishedAt": now - 3_600_000 },
            { "id": "urn:li:ugcPost:6", "commentary": "Old", "publishedAt": now - 7_200_000 }] }))),
        ("/rest/organizationalEntityShareStatistics", ok(json!({ "elements": [{ "share": POST,
            "totalShareStatistics": { "likeCount": 4, "commentCount": 2, "shareCount": 1, "impressionCount": 90 } }] }))),
        ("/rest/socialActions/urn%3Ali%3Ashare%3A5/comments", (200, json!({ "id": "13", "elements": [
            comment(11, "urn:li:person:abc", "Nice"), comment(12, "urn:li:organization:7", "Thanks")] }), vec![])),
        ("/rest/socialActions/urn%3Ali%3Ashare%3A5/comments/11", (204, Value::Null, vec![])),
    ]);
    all
}

#[tokio::test]
async fn a_company_page_is_read_and_answered() {
    let (h, ext, seen, replies) = world(page_world()).await;
    let on = json!({ "client_id": "c", "client_secret": "shh", "post_as": "page", "read_social": "yes", "manage_posts": "yes" });
    let id = signed_in(
        &h,
        &ext,
        "linkedin",
        on,
        json!({ "id": "7", "name": "Acme", "kind": "page" }),
    )
    .await;
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &id },
            doc! { "$unset": { "social.since": "" } },
        )
        .await
        .unwrap();
    social_sync::sweep(&ext, &h.records).await.unwrap();
    let values = async |kind: &str| {
        let all = sent(&h, kind).await;
        all.last()
            .map(|e| e["data"]["values"].clone())
            .unwrap_or_default()
    };
    let a = values("integrations.social-accounts.updated").await;
    assert_eq!(
        json!([
            a["name"],
            a["handle"],
            a["followers"],
            a["network"],
            a["error"],
            a["can"]["reply"],
            a["can"]["hide"],
            a["can"]["remove"]
        ]),
        json!(["Acme", "acme", 321, "linkedin", "", true, false, true]),
        "{a}"
    );
    let posts = values("integrations.social-posts.updated").await;
    let p = &posts["posts"][0];
    assert_eq!(
        json!([p["id"], p["likes"], p["comments"], p["shares"], p["views"]]),
        json!([POST, 4, 2, 1, 90])
    );
    assert_eq!(posts["posts"][1]["likes"], 0);
    let told = sent(&h, "integrations.social-comments.created").await;
    assert_eq!(told.len(), 1, "its own comment is not told");
    let c = &told[0]["data"]["values"];
    let urn = format!("urn:li:comment:({POST},11)");
    assert_eq!(
        json!([c["comment"], c["author"], c["text"], c["post"]]),
        json!([urn, "A LinkedIn member", "Nice", POST])
    );
    let lists: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.path.contains("Statistics"))
        .map(|s| s.query.clone())
        .collect();
    assert!(
        lists[0].ends_with("shares=List(urn%3Ali%3Ashare%3A5)")
            && lists[1].contains("ugcPosts=List("),
        "{lists:?}"
    );

    // Answering and deleting is done as the Page.
    let work = async |n: &str, kind: &str| {
        let v = json!({ "kind": kind, "connection": id, "target": urn, "post": POST, "text": "Come by" });
        let done = ask(&h, n, v).await;
        (done, seen.lock().unwrap().last().cloned().unwrap())
    };
    let (done, call) = work("1", "reply").await;
    assert_eq!(
        json!([done["status"], done["reference"]]),
        json!(["completed", "13"]),
        "{done}"
    );
    assert_eq!(
        json!([call.json()["actor"], call.json()["parentComment"]]),
        json!(["urn:li:organization:7", urn])
    );
    let (done, call) = work("2", "delete").await;
    assert_eq!(done["status"], "completed", "{done}");
    assert!(
        call.method == "DELETE" && call.query == "actor=urn%3Ali%3Aorganization%3A7",
        "{call:?}"
    );
    let (done, _) = work("3", "hide").await;
    assert_eq!(done["status"], "failed", "{done}");
    answer(
        &replies,
        "/rest/socialActions/urn%3Ali%3Ashare%3A5/comments/11",
        (403, json!({ "message": "no" }), vec![]),
    );
    assert_eq!(work("4", "delete").await.0["status"], "failed");
    h.drop().await;
}
