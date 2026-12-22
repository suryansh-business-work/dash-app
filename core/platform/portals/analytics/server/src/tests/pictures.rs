//! The picture behind a heatmap.

use super::*;

pub(super) const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and more";

impl World {
    /// Uploads a file as a member of the organization and answers its id.
    pub(super) async fn upload(&self, name: &str, bytes: &[u8]) -> String {
        let path = format!("/api/o/{ORG}/files");
        let (s, f) = self.h.upload(&path, name, bytes, Some(&self.owner)).await;
        assert_eq!(s, StatusCode::CREATED, "{f}");
        f["id"].as_str().unwrap().to_owned()
    }

    pub(super) async fn picture(
        &self,
        screen: &str,
        platform: &str,
        file: &str,
    ) -> (StatusCode, Value) {
        let values = json!({ "screen": screen, "platform": platform, "picture": { "id": file } });
        let body = json!({ "values": values });
        self.call(&self.owner, Method::POST, "/m/screen-pictures", Some(body))
            .await
    }
}

#[tokio::test]
async fn a_heatmap_comes_with_the_picture_of_its_screen() {
    let w = world().await;
    let (_, key) = w.source(json!({})).await;
    let click = |id: &str, platform: &str, screen: &str| {
        json!({ "eventName": "element_click", "clientEventId": id, "sessionId": id, "occurredAt": ago(20),
            "platform": platform, "screenName": screen, "properties": { "click_x": 5, "click_y": 5 } })
    };
    let events = json!({ "deviceId": "d1", "events": [
        click("c1", "web", "/shop"), click("c2", "ios", "/shop"), click("c3", "web", "/cart"),
        { "eventName": "screen_view", "clientEventId": "v1", "sessionId": "c1", "occurredAt": ago(21), "platform": "web", "screenName": "/shop" },
    ] });
    assert_eq!(
        w.ingest(Some(&key), None, events).await.0,
        StatusCode::ACCEPTED
    );
    let shop = "/analytics/heatmap?days=7&screen=/shop";

    // No picture yet.
    let (_, h) = w.get(shop).await;
    assert_eq!(h["picture"], Value::Null);

    // Only types of pictures, kept as the file of a record.
    let note = w.upload("notes.txt", b"just words").await;
    let (s, e) = w.picture("/shop", "any", &note).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let any = w.upload("shop.png", PNG).await;
    let (s, made) = w.picture("/shop", "any", &any).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    // One picture for a screen and a platform.
    let (s, e) = w.picture("/shop", "any", &any).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    // Everybody who sees heatmaps gets it, and can read the file.
    let (_, h) = w.call(&w.member, Method::GET, shop, None).await;
    assert_eq!(h["picture"]["id"], json!(any));
    assert_eq!(h["picture"]["platform"], "any");
    assert_eq!(h["picture"]["record"], made["id"]);
    let url = h["picture"]["url"].as_str().unwrap();
    assert_eq!(url, format!("/api/o/{ORG}/files/{any}"));
    let got =
        w.h.raw(Method::GET, url, Body::empty(), None, Some(&w.member))
            .await;
    assert_eq!(got.status(), StatusCode::OK);

    // Another screen has none.
    let (_, h) = w.get("/analytics/heatmap?days=7&screen=/cart").await;
    assert_eq!(h["picture"], Value::Null);

    // A picture for one platform wins on that platform, and only there.
    let phone = w.upload("shop-ios.png", PNG).await;
    assert_eq!(
        w.picture("/shop", "ios", &phone).await.0,
        StatusCode::CREATED
    );
    let (_, h) = w.get(&format!("{shop}&platform=ios")).await;
    assert_eq!(
        (&h["picture"]["id"], &h["picture"]["platform"]),
        (&json!(phone), &json!("ios"))
    );
    let (_, h) = w.get(&format!("{shop}&platform=web")).await;
    assert_eq!(h["picture"]["id"], json!(any));
    let (_, h) = w.get(shop).await;
    assert_eq!(h["picture"]["id"], json!(any));

    // A deleted picture is not shown.
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/m/screen-pictures/{}", made["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert!(s.is_success(), "{s}");
    let (_, h) = w.get(shop).await;
    assert_eq!(h["picture"], Value::Null);

    // Another organization never sees it, and the assistant's tool carries it.
    w.h.send(org_event("other", 1, "Other")).await;
    let mut mcp = w.h.mcp().await;
    let ask = json!({ "org": ORG, "period": { "days": 7, "platform": "ios" }, "screen": "/shop" });
    let out = mcp.call("get_heatmap", ask).await.unwrap();
    assert_eq!(out["picture"]["id"], json!(phone));
    let ask = json!({ "org": "other", "period": { "days": 7 }, "screen": "/shop" });
    let out = mcp.call("get_heatmap", ask).await.unwrap();
    assert_eq!(out["picture"], Value::Null);
    w.h.drop().await;
}
