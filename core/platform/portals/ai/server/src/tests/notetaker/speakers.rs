//! Who spoke in a meeting, and renaming a speaker for the whole meeting.

use super::*;

const WORDS: &str = "[00:00:05] Asha: We ship on Friday.\n[00:00:20] Ravi: Fine with me.\n[00:00:30] Asha: Great, thanks.\n[00:00:40] Just noise";

fn path(id: &str) -> String {
    nt(&format!("/meetings/{id}/speakers"))
}

impl World {
    /// A finished meeting of Asha's with the words above (the model writes its notes meanwhile).
    pub(super) async fn spoken(&self) -> String {
        let (booked, _) = tokio::join!(
            self.book(
                &self.asha,
                json!({ "title": "Call with Ravi", "transcript": { "text": WORDS } })
            ),
            self.h.ai_reply(ORG, Ok(NOTES), 300)
        );
        assert_eq!(booked.0, StatusCode::CREATED, "{}", booked.1);
        booked.1["id"].as_str().unwrap().to_owned()
    }

    async fn rename(&self, who: &str, id: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::PUT, &path(id), Some(body)).await
    }

    /// The speaker of each line of the transcript, in order.
    async fn said_by(&self, id: &str) -> Vec<String> {
        let (_, page) = self
            .get(&self.asha, &nt(&format!("/meetings/{id}/transcript")))
            .await;
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["speaker"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn names(v: &Value) -> Vec<String> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn counts_who_spoke_how_much_and_renames_them_for_the_whole_meeting() {
    let w = world_with_events().await;
    let id = w.spoken().await;
    let (s, v) = w.get(&w.asha, &path(&id)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // Lines with no end count up to the next line (at most half a minute); a line without a name is nobody's.
    assert_eq!(
        v["items"],
        json!([
            { "name": "Asha", "lines": 2, "words": 6, "seconds": 25, "share": 71 },
            { "name": "Ravi", "lines": 1, "words": 3, "seconds": 10, "share": 29 }
        ])
    );
    assert_eq!(
        (
            &v["unnamed"]["lines"],
            &v["unnamed"]["words"],
            &v["lines"],
            &v["renamed"]
        ),
        (&json!(1), &json!(2), &json!(4), &json!(0))
    );

    let (s, v) = w
        .rename(
            &w.asha,
            &id,
            json!({ "from": "Ravi", "to": " Ravi Kumar " }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (names(&v), &v["renamed"]),
        (vec!["Asha".to_owned(), "Ravi Kumar".to_owned()], &json!(1))
    );
    assert_eq!(w.said_by(&id).await, ["Asha", "Ravi Kumar", "Asha", ""]);
    let (_, trail) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/activity")))
        .await;
    let renamed = trail["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "speaker-renamed")
        .unwrap()
        .clone();
    assert_eq!(renamed["note"], "Ravi to Ravi Kumar");

    // Saying the name it has already changes nothing; a name that is there already joins the two.
    let (s, v) = w
        .rename(&w.asha, &id, json!({ "from": "Asha", "to": "Asha" }))
        .await;
    assert_eq!((s, &v["renamed"]), (StatusCode::OK, &json!(0)));
    let (s, v) = w
        .rename(&w.admin, &id, json!({ "from": "Ravi Kumar", "to": "Asha" }))
        .await;
    assert_eq!(
        (s, names(&v), &v["items"][0]["lines"]),
        (StatusCode::OK, vec!["Asha".to_owned()], &json!(3))
    );
    assert_eq!(w.said_by(&id).await, ["Asha", "Asha", "Asha", ""]);
    // The search of the transcript follows the new names.
    let (_, found) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/transcript?q=Asha")))
        .await;
    assert_eq!(found["items"].as_array().unwrap().len(), 3, "{found}");

    // What cannot be renamed says why.
    for (body, field, why) in [
        (json!({ "from": " ", "to": "A" }), "from", "Say whose name"),
        (json!({ "from": "Asha", "to": " " }), "to", "1 to 60"),
        (
            json!({ "from": "Asha", "to": "x".repeat(61) }),
            "to",
            "1 to 60",
        ),
        (json!({ "from": "Asha", "to": "A\nB" }), "to", "1 to 60"),
        (
            json!({ "from": "Nobody", "to": "A" }),
            "from",
            "Nobody in this meeting has that name.",
        ),
    ] {
        let (s, e) = w.rename(&w.asha, &id, body.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {e}");
        assert!(e["fields"][field].as_str().unwrap().contains(why), "{e}");
    }
    for body in [
        json!({ "from": "Asha" }),
        json!({ "from": "Asha", "to": "B", "more": 1 }),
    ] {
        let (s, _) = w.rename(&w.asha, &id, body.clone()).await;
        assert!(s.is_client_error(), "{body}: {s}");
    }
    assert_eq!(w.said_by(&id).await, ["Asha", "Asha", "Asha", ""]);
}

#[tokio::test]
async fn keeps_speakers_to_their_meeting_and_their_people() {
    let w = world_with_events().await;
    let ravi = w.other_member("ravi@acme.com").await;
    let id = w.spoken().await;
    // Not Ravi's: it is as if it were not there.
    assert_eq!(w.get(&ravi, &path(&id)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.rename(&ravi, &id, json!({ "from": "Ravi", "to": "R" }))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // Somebody who reads every meeting sees who spoke and renames nobody.
    w.settings(json!({ "viewerEmails": ["ravi@acme.com"] }))
        .await;
    assert_eq!(w.get(&ravi, &path(&id)).await.0, StatusCode::OK);
    assert_eq!(
        w.rename(&ravi, &id, json!({ "from": "Ravi", "to": "R" }))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    // Nobody signed in, no stranger, no other organization.
    let url = format!("/api/o/{ORG}{}", path(&id));
    assert_eq!(
        w.h.call(Method::GET, &url, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.h.call(Method::GET, &url, None, Some(&sso("stranger@x.com", false)))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    w.h.send(org_event("beta", 1, "Beta")).await;
    w.h.send(member_event("beta", "asha@acme.com", "owner", &["ai"], 1))
        .await;
    let beta = format!("/api/o/beta{}", path(&id));
    assert_eq!(
        w.h.call(Method::GET, &beta, None, Some(&w.asha)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.h.call(
            Method::PUT,
            &beta,
            Some(json!({ "from": "Ravi", "to": "R" })),
            Some(&w.asha)
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // A meeting that is not over has nobody to rename yet.
    let (_, later) = w.book(&w.asha, json!({ "title": "Later", "meetUrl": "https://meet.google.com/lll-aaaa-ttt", "consent": true, "scheduledAt": iso(now_ms() + 2 * HOUR) })).await;
    let later = later["id"].as_str().unwrap().to_owned();
    let (_, none) = w.get(&w.asha, &path(&later)).await;
    assert_eq!((&none["items"], &none["lines"]), (&json!([]), &json!(0)));
    let (s, e) = w
        .rename(&w.asha, &later, json!({ "from": "Ravi", "to": "R" }))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");

    // Words that were taken away leave no names either.
    assert_eq!(
        w.call(
            &w.asha,
            Method::DELETE,
            &nt(&format!("/meetings/{id}/transcript")),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, gone) = w.get(&w.asha, &path(&id)).await;
    assert_eq!((&gone["items"], &gone["lines"]), (&json!([]), &json!(0)));
}

#[tokio::test]
async fn gives_ai_clients_who_spoke_and_lets_them_rename() {
    let w = world_with_events().await;
    w.opens_mcp().await;
    w.other_member("ravi@acme.com").await;
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    let mut read_only = w.h.mcp_as(ORG, "asha@acme.com", false).await;
    let mut ravi = w.h.mcp_as(ORG, "ravi@acme.com", true).await;
    let id = w.spoken().await;

    let who = call(&mut asha, "get_meeting_speakers", json!({ "id": id }))
        .await
        .unwrap();
    assert_eq!(
        (names(&who), &who["unnamed"]["lines"]),
        (vec!["Asha".to_owned(), "Ravi".to_owned()], &json!(1))
    );
    assert!(
        call(&mut ravi, "get_meeting_speakers", json!({ "id": id }))
            .await
            .is_err()
    );
    let args = json!({ "id": id, "from": "Ravi", "to": "Ravi Kumar", "reason": "The full name is on the invite" });
    assert!(
        call(&mut read_only, "rename_meeting_speaker", args.clone())
            .await
            .is_err()
    );
    assert!(
        call(&mut ravi, "rename_meeting_speaker", args.clone())
            .await
            .is_err()
    );
    let mut without = args.clone();
    without.as_object_mut().unwrap().remove("reason");
    assert!(
        call(&mut asha, "rename_meeting_speaker", without)
            .await
            .is_err(),
        "a change needs its reason"
    );
    let done = call(&mut asha, "rename_meeting_speaker", args)
        .await
        .unwrap();
    assert_eq!(
        (names(&done), &done["renamed"]),
        (vec!["Asha".to_owned(), "Ravi Kumar".to_owned()], &json!(1))
    );
    assert_eq!(w.said_by(&id).await[1], "Ravi Kumar");
    assert!(
        call(
            &mut asha,
            "rename_meeting_speaker",
            json!({ "id": id, "from": "Nobody", "to": "A", "reason": "Wrong name" })
        )
        .await
        .is_err()
    );
}
