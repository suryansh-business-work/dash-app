use super::*;
use portal_engine::events::Envelope;

#[tokio::test]
async fn what_the_salon_books_with_a_person_is_not_offered_online() {
    let w = World::new().await;
    let ana = w.person("Ana").await;
    let cut = w.service("Haircut", json!({}), &[&ana]).await;
    let day = monday();
    let all = w.free(&cut, &day).await;
    assert!(all.contains(&"10:00".to_owned()));
    let (from, until) = (w.at(&day, "10:00").await, w.at(&day, "11:00").await);
    let tell = async |status: &str, person: &str, online: bool| {
        let v = json!({ "status": status, "person": person, "online": online, "startsAt": from, "endsAt": until, "busyUntil": until });
        let data =
            json!({ "id": "v1", "title": "Haircut", "values": v, "changed": [], "source": null });
        let ev = Envelope::new("salon.visits.updated", "salon", ORG, HAND, 0, data);
        w.h.send(ev).await;
    };
    tell("open", "Ana@aurora.test", false).await;
    tell("open", "Ana@aurora.test", false).await;
    let left = w.free(&cut, &day).await;
    assert!(!left.contains(&"10:00".to_owned()) && left.contains(&"11:00".to_owned()));
    for (status, person, online) in [
        ("cancelled", "ana@aurora.test", false),
        ("open", "", false),
        ("open", "else@aurora.test", false),
        ("open", "ana@aurora.test", true),
    ] {
        tell(status, person, online).await;
        assert_eq!(w.free(&cut, &day).await, all, "{status} {person} {online}");
    }
}
