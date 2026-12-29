//! "Comment GUIDE and get the PDF": a file handed over in a direct message to whoever comments, and the words under
//! the post that follow it.

use super::*;

fn giveaway(name: &str, more: Value) -> Value {
    let mut data =
        json!({ "name": name, "on": true, "trigger": "comment", "action": "message", "words": [] });
    for (k, x) in more.as_object().unwrap() {
        data[k] = x.clone();
    }
    json!({ "data": data })
}

#[tokio::test]
async fn who_comments_gets_the_file_and_then_hears_of_it() {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;

    for (field, more) in [
        ("words", json!({ "text": "x" })),
        (
            "any",
            json!({ "text": "x", "any": true, "trigger": "message" }),
        ),
        (
            "posts",
            json!({ "text": "x", "words": ["a"], "trigger": "message", "posts": ["p1"] }),
        ),
        (
            "link",
            json!({ "text": "x", "any": true, "link": "http://x.test/a.pdf" }),
        ),
        (
            "public",
            json!({ "text": "x", "any": true, "action": "reply", "public": "Sent" }),
        ),
        ("text", json!({ "text": "Here: {link}", "any": true })),
    ] {
        let body = Some(giveaway("Bad", more));
        let v = w
            .refused(&w.owner, Method::POST, "/social/rules", body, BAD)
            .await;
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }

    let save = |v: Value| w.ok(&w.owner, Method::POST, "/social/rules", Some(v));
    // Made first, asked last: the rule of the post comes before the one for every comment.
    save(giveaway(
        "Thanks",
        json!({ "any": true, "words": ["ignored"], "text": "Thank you {first_name}!" }),
    ))
    .await;
    save(giveaway(
        "Guide",
        json!({ "words": ["GUIDE"], "posts": ["p1"], "text": "Here is your guide, {first_name}",
            "link": "https://files.test/guide.pdf", "public": "Sent! Look in your messages." }),
    ))
    .await;
    save(giveaway(
        "Elsewhere",
        json!({ "words": ["GUIDE"], "posts": ["other"], "text": "Another one" }),
    ))
    .await;

    // Quiet hours are on, and somebody who asks is still answered.
    let hour = crate::util::hour_of(now_ms(), 0);
    w.set(
        json!({ "rules": true, "accounts": ["c1"], "delay": 0, "quietOn": true, "quietFrom": hour,
        "quietTo": (hour + 2) % 24, "offset": 0, "daily": 1 }),
    )
    .await;

    let now = now_ms() + 1005;
    w.comment("g1", "asha", "guide please", now).await;
    w.minute().await;
    w.minute().await;
    let told = w.h.told(REQUEST).await;
    assert_eq!(
        told.len(),
        1,
        "nothing under the post before the message is out: {told:?}"
    );
    assert_eq!(
        (&told[0]["kind"], &told[0]["text"]),
        (
            &json!("private-reply"),
            &json!("Here is your guide, asha\nhttps://files.test/guide.pdf")
        )
    );
    w.answer(true, json!({ "ids": ["m1"] })).await;
    w.minute().await;
    let told = w.h.told(REQUEST).await;
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(
        (&told[1]["kind"], &told[1]["target"], &told[1]["text"]),
        (
            &json!("reply"),
            &json!("g1"),
            &json!("Sent! Look in your messages.")
        )
    );
    w.answer(true, Value::Null).await;

    // Asking twice brings it once; anything else gets the answer for every comment, past the day's limit of one.
    w.comment("g2", "asha", "GUIDE", now + 1).await;
    w.comment("g3", "ben", "nice", now + 2).await;
    w.minute().await;
    w.minute().await;
    let told = w.h.told(REQUEST).await;
    assert_eq!(told.len(), 3, "{told:?}");
    assert_eq!(
        (&told[2]["target"], &told[2]["text"]),
        (&json!("g3"), &json!("Thank you ben!"))
    );
    let skipped = w.see("/social/actions?state=skipped").await;
    let why = skipped["actions"].to_string();
    assert!(
        why.contains("not long ago") && why.contains("did not go out"),
        "{why}"
    );
    let rules = w.see("/social/rules").await;
    let sent: Vec<_> = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap(), r["sentThisWeek"].as_i64()))
        .collect();
    assert_eq!(
        sent,
        [
            ("Thanks", Some(0)),
            ("Guide", Some(1)),
            ("Elsewhere", Some(0))
        ]
    );
    w.h.drop().await;
}
