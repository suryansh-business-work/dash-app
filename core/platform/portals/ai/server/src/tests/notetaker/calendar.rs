//! The note taker joining the meetings of connected calendars; Integrations is played by the test.

use super::*;
use crate::notetaker::read_calendars;

const ROOM: &str = "https://meet.google.com/xyz-abcd-efg";

fn account(id: &str, email: &str, by: &str) -> Value {
    json!({ "id": id, "name": "Calendar", "account": email, "by": by, "problem": null })
}

fn event(id: &str, link: &str, minutes: i64) -> Value {
    // Milliseconds that end in no zero: a time is kept without those.
    let start = iso((now_ms() / 1000 + minutes * 60) * 1000 + 123);
    json!({ "id": id, "title": format!("Meeting {id}"), "start": start, "end": "", "link": link,
        "organizer": "", "people": 2, "guests": ["Ravi@blue.in", "room", "ravi@blue.in"] })
}

impl World {
    /// Answers what the portal asks Integrations until `n` questions are answered.
    pub(super) async fn integrations(
        &self,
        n: usize,
        of: impl Fn(&str, &str) -> Result<Value, String>,
    ) {
        let asks = self.h.records.db.collection::<Document>("_asks");
        let mut done = 0;
        while done < n {
            let Some(d) = asks.find_one(doc! { "status": "queued" }).await.unwrap() else {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                continue;
            };
            let asked: Value = serde_json::from_str(d.get_str("asked").unwrap()).unwrap();
            let values = match of(
                d.get_str("kind").unwrap(),
                asked["connection"].as_str().unwrap(),
            ) {
                Ok(data) => json!({ "status": "completed", "data": data }),
                Err(why) => json!({ "status": "failed", "error": why }),
            };
            let source = format!("ai.connection-requests:{}", d.get_str("_id").unwrap());
            let data = json!({ "id": format!("a{done}"), "title": "", "values": values, "changed": [], "source": source });
            let kind = "integrations.connection-answers.created";
            self.h
                .send(Envelope::new(kind, "integrations", ORG, "", 0, data))
                .await;
            done += 1;
        }
    }

    /// One round, with these calendars and what is in each.
    async fn round(&self, calendars: &[(Value, Result<Value, String>)]) {
        let asked = 1 + calendars
            .iter()
            .filter(|(a, _)| a["problem"].is_null())
            .count();
        self.round_of(asked, calendars).await;
    }

    async fn round_of(&self, asked: usize, calendars: &[(Value, Result<Value, String>)]) {
        let answers = |kind: &str, connection: &str| {
            if kind == "calendar.accounts" {
                return Ok(
                    json!({ "accounts": calendars.iter().map(|(a, _)| a).collect::<Vec<_>>() }),
                );
            }
            let (_, events) = calendars
                .iter()
                .find(|(a, _)| a["id"] == connection)
                .unwrap();
            events.clone().map(|e| json!({ "events": e }))
        };
        let (round, ()) = tokio::join!(
            read_calendars(self.h.records.clone()),
            self.integrations(asked, answers)
        );
        round.unwrap();
    }

    async fn joins_calendars(&self) {
        self.settings(json!({ "calendarJoin": true })).await;
    }

    async fn calendars(&self) -> Value {
        let (s, v) = self.get(&self.admin, &nt("/calendars")).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// The title, status and time of every meeting, by title.
    async fn meetings(&self) -> Vec<(String, String, String)> {
        let mut all: Vec<_> = self
            .h
            .records
            .all(ORG, "meetings", &serde_json::Map::new())
            .await
            .unwrap()
            .iter()
            .map(|m| {
                let part = |k: &str| m.values[k].as_str().unwrap_or_default().to_owned();
                assert_eq!(
                    (&m.values["consent"], part("owner").as_str()),
                    (&json!(true), "asha@acme.com")
                );
                (part("title"), part("status"), part("scheduledAt"))
            })
            .collect();
        all.sort();
        all
    }
}

#[tokio::test]
async fn books_moves_and_cancels_what_the_calendar_says() {
    let w = world_with_events().await;
    w.joins_calendars().await;
    let mine = || account("c1", "Asha@acme.com", "owner@acme.com");
    let (one, two) = (event("one", LINK, 60), event("two", ROOM, 120));
    let other = [
        event("zoom", "https://zoom.us/j/1", 60),
        event("over", "https://meet.google.com/aaa-bbbb-ccc", -60),
    ];
    let mut events = vec![one.clone(), two.clone()];
    events.extend(other);
    w.round(&[(mine(), Ok(json!(events)))]).await;
    let at = |e: &Value| e["start"].as_str().unwrap().to_owned();
    let row =
        |title: &str, status: &str, start: String| (title.to_owned(), status.to_owned(), start);
    assert_eq!(
        w.meetings().await,
        [
            row("Meeting one", "scheduled", at(&one)),
            row("Meeting two", "scheduled", at(&two))
        ]
    );
    let said = w.calendars().await;
    assert_eq!(
        said["accounts"],
        json!([{ "id": "c1", "name": "asha@acme.com", "owner": "asha@acme.com", "meetings": 2, "problem": null }])
    );
    assert!(said["at"].is_string() && said["error"].is_null(), "{said}");

    let guests = |m: &Value| m["guests"].clone();
    let (_, listed) = w.get(&w.admin, &nt("/meetings")).await;
    let two_of = listed["items"].as_array().unwrap();
    assert!(
        two_of.iter().all(|m| guests(m) == json!(["ravi@blue.in"])),
        "{listed}"
    );

    // The same again changes nothing; a new time moves the meeting; one that is gone is cancelled.
    let moved = event("one", LINK, 90);
    w.round(&[(mine(), Ok(json!([one, two])))]).await;
    w.round(&[(mine(), Ok(json!([moved])))]).await;
    let after = [
        row("Meeting one", "scheduled", at(&moved)),
        row("Meeting two", "cancelled", at(&two)),
    ];
    assert_eq!(w.meetings().await, after);

    // A calendar that cannot be read, or Integrations not answering, cancels nothing.
    w.round(&[(mine(), Err("Google said no.".into()))]).await;
    assert_eq!(
        w.calendars().await["accounts"][0]["problem"],
        "Google said no."
    );
    assert_eq!(w.meetings().await, after);

    // A person who cancelled it here is not overruled, not even when it moves again.
    let id =
        w.h.records
            .all(ORG, "meetings", &serde_json::Map::new())
            .await
            .unwrap();
    let id = id
        .iter()
        .find(|m| m.values["title"] == "Meeting one")
        .unwrap()
        .id
        .clone();
    let (s, _) = w.act(&w.asha, &id, "cancel").await;
    assert_eq!(s, StatusCode::OK);
    w.round(&[(mine(), Ok(json!([event("one", LINK, 30)])))])
        .await;
    assert_eq!(w.meetings().await[0].1, "cancelled");
    // A meeting that was deleted here is left alone too.
    let (s, _) = w
        .call(
            &w.asha,
            Method::DELETE,
            &nt(&format!("/meetings/{id}")),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    w.round(&[(mine(), Ok(json!([event("one", LINK, 40)])))])
        .await;
    w.round(&[(mine(), Ok(json!([])))]).await;
    assert_eq!(w.meetings().await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn books_for_who_connected_it_and_says_what_is_wrong() {
    let w = world_with_events().await;
    w.joins_calendars().await;
    let shared = account("c1", "team@group.example", "asha@acme.com");
    let twice = account("c2", "asha@acme.com", "");
    let stranger = account("c3", "someone@else.example", "gone@else.example");
    let nobody = account("c4", "", "gone@else.example");
    let mut broken = account("c5", "", "asha@acme.com");
    broken["problem"] = json!("Sign in again.");
    let same = || Ok(json!([event("one", LINK, 60)]));
    let all = [
        (shared, same()),
        (twice, same()),
        (stranger, same()),
        (nobody, same()),
        (broken, same()),
    ];
    w.round_of(3, &all).await;
    assert_eq!(
        w.meetings().await.len(),
        1,
        "one meeting in two calendars is joined once"
    );
    let said = w.calendars().await;
    let problem = |i: usize| {
        said["accounts"][i]["problem"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!((problem(0), problem(1)), (String::new(), String::new()));
    assert!(
        problem(2).contains("someone@else.example is not a member"),
        "{said}"
    );
    assert!(problem(3).contains("Nobody who may use"), "{said}");
    assert_eq!(
        (problem(4).as_str(), &said["accounts"][4]["name"]),
        ("Sign in again.", &json!("Calendar"))
    );

    let answers = |_: &str, _: &str| Err("Integrations is busy.".to_owned());
    let (round, ()) = tokio::join!(
        read_calendars(w.h.records.clone()),
        w.integrations(1, answers)
    );
    round.unwrap();
    assert_eq!(w.calendars().await["error"], "Integrations is busy.");
    assert_eq!(w.meetings().await[0].1, "scheduled");

    // Switched off: what was booked from the calendars is cancelled, and nobody asks Integrations.
    w.settings(json!({ "calendarJoin": false })).await;
    let (s, v) = w.post(&w.admin, &nt("/calendars"), json!({})).await;
    assert_eq!((s, &v["accounts"]), (StatusCode::OK, &json!([])), "{v}");
    assert_eq!(w.meetings().await[0].1, "cancelled");
    let (s, _) = w.get(&w.asha, &nt("/calendars")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}
