//! "Delete my account" in the apps, end to end; Tech is played by its events.

use crate::kit::{Get, now_ms, patch, stamp, vals};
use crate::leaving::MODULE;
use crate::tests::{BOSS, ORG, World, ok};
use axum::http::Method;
use portal_engine::calendar::{add_days, day_label};
use portal_engine::customer::HEADER;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView};
use serde_json::{Value, json};

const IDA: &str = "+919876543210";
const BEN: &str = "+919000000001";

impl World {
    async fn enter(&self, phone: &str, name: &str) -> String {
        let v = self.sign_in(phone, name).await;
        v["session"].as_str().unwrap().to_owned()
    }

    async fn sees(&self, key: &str, route: &str) -> String {
        let path = format!("/me/screens/{route}");
        ok(self.app(Method::GET, &path, json!({}), key).await).to_string()
    }

    async fn asks(&self, key: &str) -> String {
        ok(self
            .app(Method::POST, "/me/deletion/code", json!({}), key)
            .await);
        self.code().await
    }

    async fn confirms(&self, key: &str, code: &str) -> (u16, Value) {
        let body = json!({ "code": code, "reason": "Moving away" });
        let (s, v) = self.app(Method::POST, "/me/deletion", body, key).await;
        (s.as_u16(), v)
    }

    async fn wishes(&self) -> Vec<RecordView> {
        self.all(MODULE).await
    }

    /// What Tech says about a wish.
    async fn tech(&self, verb: &str, wish: &str, status: &str, day: &str) {
        self.tech_in(ORG, verb, wish, status, day).await;
    }

    async fn tech_in(&self, org: &str, verb: &str, wish: &str, status: &str, day: &str) {
        let v = json!({ "email": IDA, "status": status, "scheduledDeleteAt": day });
        let source = format!("customers.account-deletions:{wish}");
        let data =
            json!({ "id": "t1", "title": IDA, "values": v, "changed": [], "source": source });
        let kind = format!("tech.deletion-requests.{verb}");
        self.h
            .send(Envelope::new(&kind, "tech", org, "system", 1, data))
            .await;
    }
}

fn state(wish: &RecordView) -> [String; 2] {
    ["status", "goesOn"].map(|k| wish.s(k).to_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_asks_sees_the_day_and_keeps_the_account() {
    let w = World::new().await;
    let ida = w.enter(IDA, "Ida Moe").await;
    let day = add_days(&stamp(now_ms())[..10], 30);
    assert!(w.sees(&ida, "profile").await.contains("Delete my account"));
    let about = w.sees(&ida, "profile/delete").await;
    assert!(
        about.contains("what the law and our accounts need") && about.contains("/me/deletion/code")
    );

    let code = w.asks(&ida).await;
    let letter = w.all("notices").await.pop().unwrap();
    assert_eq!((letter.s("phone"), letter.s("channel")), (IDA, "whatsapp"));
    assert!(letter.s("body").contains("to delete your account"));
    assert!(
        w.sees(&ida, "profile/delete/code")
            .await
            .contains("leave.code")
    );

    // A wrong code, a sign-in code and too many words ask for nothing.
    let wrong = if code == "000000" { "111111" } else { "000000" };
    assert_eq!(w.confirms(&ida, wrong).await.0, 422);
    ok(w.app(Method::POST, "/code", json!({ "phone": IDA }), "")
        .await);
    let sign_in = w.code().await;
    if sign_in != code {
        assert_eq!(w.confirms(&ida, &sign_in).await.0, 422);
    }
    let long = json!({ "code": code, "reason": "x".repeat(1001) });
    let said = w.app(Method::POST, "/me/deletion", long, &ida).await;
    assert_eq!(said.0, 422);
    assert_eq!(
        w.app(Method::POST, "/me/deletion", json!({ "code": code }), "")
            .await
            .0,
        401
    );
    assert!(w.wishes().await.is_empty());

    // The right one does. Asking again changes nothing, and the day comes from Tech.
    let (s, v) = w.confirms(&ida, &code).await;
    assert_eq!((s, &v), (200, &json!({ "state": "waiting", "day": null })));
    let wish = w.wishes().await.pop().unwrap();
    assert_eq!((wish.s("phone"), wish.s("reason")), (IDA, "Moving away"));
    assert!(
        w.sees(&ida, "profile/delete")
            .await
            .contains("working out the day")
    );
    w.tech("created", &wish.id, "pending", &day).await;
    let (_, v) = w.confirms(&ida, "000000").await;
    assert_eq!(v["day"], json!(day));
    assert_eq!(w.wishes().await.len(), 1);
    let told = format!("deleted on {}", day_label(&day));
    for route in ["profile", "profile/delete", "profile/delete/code"] {
        let shown = w.sees(&ida, route).await;
        assert!(
            shown.contains(&told) && shown.contains("Keep my account"),
            "{route}: {shown}"
        );
    }
    let letter = w.all("notices").await.pop().unwrap();
    assert!(letter.s("body").contains(&day_label(&day)) && letter.s("phone") == IDA);

    // Until then everything works, and one tap keeps the account.
    ok(w.app(Method::GET, "/me", json!({}), &ida).await);
    ok(
        w.app(Method::POST, "/me/deletion/withdraw", json!({}), &ida)
            .await,
    );
    let again = w.app(Method::POST, "/me/deletion/withdraw", json!({}), &ida);
    assert_eq!(again.await.0, 409);
    assert_eq!(
        state(&w.wishes().await[0]),
        ["kept".to_owned(), day.clone()]
    );
    // What was taken back stays so, whatever comes late.
    w.tech("updated", &wish.id, "completed", &day).await;
    assert_eq!(w.wishes().await[0].s("status"), "kept");
    ok(w.app(Method::GET, "/me", json!({}), &ida).await);
    // The code did its work.
    assert_eq!(w.confirms(&ida, &code).await.0, 422);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_one_who_asked_is_signed_out_and_only_at_the_end() {
    let w = World::new().await;
    let (ida, ben) = (w.enter(IDA, "Ida Moe").await, w.enter(BEN, "Ben Ray").await);
    let tablet = w.enter(IDA, "").await;
    let day = stamp(now_ms())[..10].to_owned();
    let code = w.asks(&ida).await;
    // Somebody else's code is no proof.
    assert_eq!(w.confirms(&ben, &code).await.0, 422);
    assert_eq!(w.confirms(&ida, &code).await.0, 200);
    let wish = w.wishes().await.pop().unwrap();
    assert!(!w.sees(&ben, "profile").await.contains("will be deleted"));
    let bens = w.app(Method::POST, "/me/deletion/withdraw", json!({}), &ben);
    assert_eq!(bens.await.0, 409);

    // Moved, and the first word again after it; another organization's Tech and other sources change nothing.
    let later = add_days(&day, 9);
    w.tech("updated", &wish.id, "pending", &later).await;
    w.tech("created", &wish.id, "pending", &day).await;
    w.tech_in("other", "updated", &wish.id, "completed", &day)
        .await;
    w.tech("updated", "nobody", "completed", &day).await;
    w.tech("updated", &wish.id, "odd", &day).await;
    w.tell(
        "tech.deletion-requests.updated",
        "t2",
        json!({ "status": "completed" }),
    )
    .await;
    assert_eq!(state(&w.wishes().await[0]), ["waiting".to_owned(), later]);
    ok(w.app(Method::GET, "/me", json!({}), &ida).await);

    w.tech("updated", &wish.id, "completed", &day).await;
    w.tech("updated", &wish.id, "completed", &day).await;
    assert_eq!(w.wishes().await[0].s("status"), "done");
    for key in [&ida, &tablet] {
        assert_eq!(w.app(Method::GET, "/me", json!({}), key).await.0, 401);
    }
    ok(w.app(Method::GET, "/me", json!({}), &ben).await);
    // No records are erased here: the team does that, as Tech's page tells it.
    assert_eq!(w.all("customers").await.len(), 2);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_team_refuses_or_keeps_and_a_changed_number_does_not_ask() {
    let w = World::new().await;
    let ida = w.enter(IDA, "Ida Moe").await;
    for (status, here, words) in [
        ("rejected", "refused", "cannot delete your account now"),
        ("cancelled", "kept", "Your account stays"),
    ] {
        let code = w.asks(&ida).await;
        assert_eq!(w.confirms(&ida, &code).await.0, 200);
        let wish = w.wishes().await.pop().unwrap();
        w.tech("updated", &wish.id, status, "2030-01-01").await;
        assert_eq!(w.wishes().await.pop().unwrap().s("status"), here);
        let letter = w.all("notices").await.pop().unwrap();
        assert!(letter.s("body").contains(words), "{}", letter.s("body"));
        assert!(w.sees(&ida, "profile").await.contains("Delete my account"));
    }
    // The team gave the record another number: the old phone cannot delete it.
    let c = w.all("customers").await.pop().unwrap();
    let moved = vals(json!({ "phone": BEN, "phoneKey": "9000000001" }));
    let who = Actor::person(BOSS);
    patch(&w.h.records, ORG, "customers", &c.id, &moved, &who)
        .await
        .unwrap();
    let said = w
        .app(Method::POST, "/me/deletion/code", json!({}), &ida)
        .await;
    assert_eq!(said.0, 409);
    // A key of this organization opens nothing in another one.
    let there = "/api/public/customers/other/me/deletion/code";
    let key = [(HEADER, ida.as_str())];
    let said =
        w.h.call_with(Method::POST, there, Some(json!({})), None, &key)
            .await;
    assert_eq!(said.0, 401);
    w.h.drop().await;
}
