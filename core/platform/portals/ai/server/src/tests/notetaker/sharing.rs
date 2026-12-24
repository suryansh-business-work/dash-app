//! Sharing a meeting with colleagues: who may do it, who then reads it, and what the organization's switch does.

use super::*;

fn path(id: &str) -> String {
    nt(&format!("/meetings/{id}/sharing"))
}

impl World {
    async fn share(&self, who: &str, id: &str, emails: Value) -> (StatusCode, Value) {
        self.call(
            who,
            Method::PUT,
            &path(id),
            Some(json!({ "emails": emails })),
        )
        .await
    }

    /// The ids a person finds in the list, with the scope asked for.
    async fn found(&self, who: &str, bucket: &str, scope: &str) -> Vec<String> {
        let (s, list) = self
            .get(
                who,
                &nt(&format!("/meetings?bucket={bucket}&scope={scope}")),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{list}");
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The people kept for sharing, whatever the meetings say.
    async fn kept_shares(&self) -> u64 {
        self.h
            .records
            .db
            .collection::<Document>("_notetaker_shares")
            .count_documents(doc! { "orgId": ORG })
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn lets_the_owner_share_a_meeting_and_the_colleagues_read_it() {
    let w = world_with_events().await;
    let ravi = w.other_member("ravi@acme.com").await;
    let mia = w.other_member("mia@acme.com").await;
    let id = w.spoken().await;

    let (s, v) = w.get(&w.asha, &path(&id)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v,
        json!({ "enabled": true, "canShare": true, "max": 20, "sharedWithMe": false, "sharedWith": [] })
    );
    // Nobody sees what is not theirs yet, not even that it is there.
    assert_eq!(w.get(&ravi, &path(&id)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.share(&ravi, &id, json!(["ravi@acme.com"])).await.0,
        StatusCode::NOT_FOUND
    );

    // The list is cleaned: addresses are lower case, said once, and the owner is not on it.
    let (s, v) = w
        .share(
            &w.asha,
            &id,
            json!([" Ravi@acme.com", "ravi@acme.com", "asha@acme.com"]),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["sharedWith"], json!(["ravi@acme.com"]));
    // Saying the same again changes nothing and adds nothing to the trail.
    assert_eq!(
        w.share(&w.asha, &id, json!(["ravi@acme.com"])).await.0,
        StatusCode::OK
    );
    let (_, trail) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/activity")))
        .await;
    let shared: Vec<&Value> = trail["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "shared")
        .collect();
    assert_eq!(shared.len(), 1, "{trail}");
    assert_eq!(shared[0]["note"], "ravi@acme.com");

    // Ravi reads all of it and changes none of it.
    let m = w.meeting(&ravi, &id).await;
    assert_eq!(
        (&m["sharedWithMe"], &m["canChange"], &m["owner"]),
        (&json!(true), &json!(false), &json!("asha@acme.com"))
    );
    assert_eq!(
        m["sharing"],
        json!({ "enabled": true, "canShare": false, "max": 20, "sharedWithMe": true, "sharedWith": [] })
    );
    for what in ["notes", "transcript", "activity", "export"] {
        assert_eq!(
            w.get(&ravi, &nt(&format!("/meetings/{id}/{what}"))).await.0,
            StatusCode::OK,
            "{what}"
        );
    }
    assert_eq!(
        w.get(&ravi, &nt(&format!("/meetings/{id}/speakers")))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(w.get(&ravi, &path(&id)).await.1["sharedWithMe"], true);
    for what in ["cancel", "join", "retry", "regenerate", "review"] {
        assert_eq!(
            w.act(&ravi, &id, what).await.0,
            StatusCode::FORBIDDEN,
            "{what}"
        );
    }
    assert_eq!(
        w.call(&ravi, Method::DELETE, &nt(&format!("/meetings/{id}")), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.share(&ravi, &id, json!(["mia@acme.com"])).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.call(
            &ravi,
            Method::PUT,
            &nt(&format!("/meetings/{id}/speakers")),
            Some(json!({ "from": "A", "to": "B" }))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    // Somebody who was not named still cannot.
    assert_eq!(w.get(&mia, &path(&id)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.get(&mia, &nt(&format!("/meetings/{id}"))).await.0,
        StatusCode::NOT_FOUND
    );

    // The tabs: everything I can see, only mine, only what others shared with me.
    assert_eq!(
        w.found(&ravi, "completed", "").await,
        std::slice::from_ref(&id)
    );
    assert_eq!(
        w.found(&ravi, "completed", "shared").await,
        std::slice::from_ref(&id)
    );
    assert!(w.found(&ravi, "completed", "mine").await.is_empty());
    assert_eq!(
        w.found(&w.asha, "completed", "mine").await,
        std::slice::from_ref(&id)
    );
    assert!(w.found(&w.asha, "completed", "shared").await.is_empty());
    assert!(w.found(&mia, "completed", "").await.is_empty());
    let (_, list) = w.get(&ravi, &nt("/meetings?bucket=completed")).await;
    assert_eq!(list["items"][0]["sharedWithMe"], true);
    let (_, list) = w.get(&w.asha, &nt("/meetings?bucket=completed")).await;
    assert_eq!(list["items"][0]["sharedWithMe"], false);

    // A manager changes who it is shared with: Ravi loses it, Mia gets it.
    let (s, v) = w.share(&w.admin, &id, json!(["mia@acme.com"])).await;
    assert_eq!(
        (s, &v["sharedWith"]),
        (StatusCode::OK, &json!(["mia@acme.com"]))
    );
    assert_eq!(
        w.get(&ravi, &nt(&format!("/meetings/{id}"))).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.get(&mia, &nt(&format!("/meetings/{id}"))).await.0,
        StatusCode::OK
    );
    // Asha is told who sees her meeting, and an empty list stops sharing.
    assert_eq!(
        w.get(&w.asha, &path(&id)).await.1["sharedWith"],
        json!(["mia@acme.com"])
    );
    let (s, v) = w.share(&w.asha, &id, json!([])).await;
    assert_eq!((s, &v["sharedWith"]), (StatusCode::OK, &json!([])));
    assert_eq!(w.kept_shares().await, 0);
    assert_eq!(
        w.get(&mia, &nt(&format!("/meetings/{id}"))).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, trail) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/activity")))
        .await;
    assert!(
        trail["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "unshared")
    );
}

#[tokio::test]
async fn shares_only_with_people_who_may_use_the_note_taker() {
    let w = world().await;
    w.other_member("ravi@acme.com").await;
    w.h.send(member_event(ORG, "noai@acme.com", "member", &["crm"], 1))
        .await;
    let id = w.booked().await;
    let many: Vec<String> = (0..21).map(|i| format!("p{i}@acme.com")).collect();
    for (emails, why) in [
        (json!(["not-an-email"]), "is not an email address"),
        (
            json!(["ghost@x.com"]),
            "is not a member of this organization",
        ),
        (json!(["noai@acme.com"]), "cannot open the AI portal"),
        (json!(many), "at most"),
    ] {
        let (s, e) = w.share(&w.asha, &id, emails.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{emails}: {e}");
        assert!(e["fields"]["emails"].as_str().unwrap().contains(why), "{e}");
    }
    // One bad name saves nothing.
    assert_eq!(
        w.share(&w.asha, &id, json!(["ravi@acme.com", "ghost@x.com"]))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(w.kept_shares().await, 0);
    // The body is exactly a list of addresses.
    for body in [
        json!({}),
        json!({ "emails": ["ravi@acme.com"], "more": 1 }),
        json!({ "emails": "ravi@acme.com" }),
    ] {
        let (s, _) = w
            .call(&w.asha, Method::PUT, &path(&id), Some(body.clone()))
            .await;
        assert!(s.is_client_error(), "{body}: {s}");
    }
    // Nobody who is not signed in or not a member, and no other organization.
    assert_eq!(
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}{}", path(&id)),
            None,
            None
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}{}", path(&id)),
            None,
            Some(&sso("stranger@x.com", false))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    w.h.send(org_event("beta", 1, "Beta")).await;
    w.h.send(member_event("beta", "asha@acme.com", "owner", &["ai"], 1))
        .await;
    let (s, _) =
        w.h.call(
            Method::PUT,
            &format!("/api/o/beta{}", path(&id)),
            Some(json!({ "emails": [] })),
            Some(&w.asha),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // People who read every meeting do not share one: it is not theirs.
    w.settings(json!({ "viewerEmails": ["ravi@acme.com"] }))
        .await;
    let ravi = sso("ravi@acme.com", false);
    assert_eq!(w.get(&ravi, &path(&id)).await.0, StatusCode::OK);
    assert_eq!(
        w.share(&ravi, &id, json!(["asha@acme.com"])).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(w.get(&ravi, &path(&id)).await.1["canShare"], false);
}

#[tokio::test]
async fn follows_the_switch_of_the_organization_and_goes_with_the_meeting() {
    let w = world().await;
    let ravi = w.other_member("ravi@acme.com").await;
    let id = w.booked().await;
    assert_eq!(
        w.share(&w.asha, &id, json!(["ravi@acme.com"])).await.0,
        StatusCode::OK
    );
    assert_eq!(
        w.get(&w.admin, &nt("/settings")).await.1["allowSharing"],
        true
    );

    // Switched off: what was shared is read by its owner and the managers only, and nothing new is shared.
    w.settings(json!({ "allowSharing": false })).await;
    assert_eq!(
        w.get(&ravi, &nt(&format!("/meetings/{id}"))).await.0,
        StatusCode::NOT_FOUND
    );
    assert!(w.found(&ravi, "upcoming", "").await.is_empty());
    assert!(w.found(&ravi, "upcoming", "shared").await.is_empty());
    let (_, v) = w.get(&w.asha, &path(&id)).await;
    assert_eq!(
        (&v["enabled"], &v["sharedWith"], &v["sharedWithMe"]),
        (&json!(false), &json!(["ravi@acme.com"]), &json!(false))
    );
    let (s, e) = w
        .share(&w.asha, &id, json!(["ravi@acme.com", "dev@acme.com"]))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(e["error"].as_str().unwrap().contains("switched off"), "{e}");
    // The people can still be taken off the list.
    assert_eq!(w.share(&w.asha, &id, json!([])).await.0, StatusCode::OK);
    assert_eq!(w.kept_shares().await, 0);

    // Switched on again, and a deleted meeting leaves no list of people behind.
    w.settings(json!({ "allowSharing": true })).await;
    assert_eq!(
        w.share(&w.asha, &id, json!(["ravi@acme.com"])).await.0,
        StatusCode::OK
    );
    assert_eq!(w.kept_shares().await, 1);
    assert_eq!(
        w.call(
            &w.asha,
            Method::DELETE,
            &nt(&format!("/meetings/{id}")),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(w.kept_shares().await, 0);
}

#[tokio::test]
async fn gives_ai_clients_the_sharing_of_a_meeting() {
    let w = world().await;
    w.opens_mcp().await;
    w.other_member("ravi@acme.com").await;
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    let mut read_only = w.h.mcp_as(ORG, "asha@acme.com", false).await;
    let mut ravi = w.h.mcp_as(ORG, "ravi@acme.com", true).await;
    let id = w.booked().await;

    let none = call(&mut asha, "get_meeting_sharing", json!({ "id": id }))
        .await
        .unwrap();
    assert_eq!(
        (&none["canShare"], &none["sharedWith"]),
        (&json!(true), &json!([]))
    );
    assert!(
        call(
            &mut read_only,
            "share_meeting",
            json!({ "id": id, "emails": ["ravi@acme.com"], "reason": "Read only" })
        )
        .await
        .is_err()
    );
    assert!(
        call(
            &mut asha,
            "share_meeting",
            json!({ "id": id, "emails": ["ravi@acme.com"] })
        )
        .await
        .is_err(),
        "a change needs its reason"
    );
    assert!(
        call(&mut ravi, "get_meeting", json!({ "id": id }))
            .await
            .is_err()
    );
    let shared = call(
        &mut asha,
        "share_meeting",
        json!({ "id": id, "emails": ["ravi@acme.com"], "reason": "Ravi was in the call" }),
    )
    .await
    .unwrap();
    assert_eq!(shared["sharedWith"], json!(["ravi@acme.com"]));
    assert_eq!(
        call(&mut ravi, "get_meeting", json!({ "id": id }))
            .await
            .unwrap()["title"],
        "Weekly sync"
    );
    let theirs = call(&mut ravi, "get_meeting_sharing", json!({ "id": id }))
        .await
        .unwrap();
    assert_eq!(
        (&theirs["sharedWithMe"], &theirs["sharedWith"]),
        (&json!(true), &json!([]))
    );
    assert!(
        call(
            &mut ravi,
            "share_meeting",
            json!({ "id": id, "emails": [], "reason": "Not mine" })
        )
        .await
        .is_err()
    );
    let list = call(&mut ravi, "list_meetings", json!({ "scope": "shared" }))
        .await
        .unwrap();
    assert_eq!(list["total"], 1, "{list}");
    let mut dev = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    let set = call(
        &mut dev,
        "update_notetaker_settings",
        json!({ "allow_sharing": false, "reason": "No sharing for now" }),
    )
    .await
    .unwrap();
    assert_eq!(set["allowSharing"], false);
}
