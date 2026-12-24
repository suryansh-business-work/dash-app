//! What a person paid: the copy Admin keeps of Finance's payments, told twice, late and for other organizations, and who
//! may see it.

use super::*;

const PATH: &str = "/members/member@acme.com/payments";

impl World {
    /// Finance tells of a payment, as it was at `at` (a time of 10 December).
    async fn finance(&self, org: &str, what: &str, id: &str, at: &str, values: Value) {
        let data =
            json!({ "id": id, "title": id, "values": values, "changed": [], "source": null });
        let kind = format!("finance.payments.{what}");
        let mut ev = Envelope::new(&kind, "finance", org, "olga@acme.com", 0, data);
        ev.occurred_at = format!("2026-12-10T{at}.000Z");
        self.h.send(ev.clone()).await;
        ev.id = format!("{}-again", ev.id);
        self.h.send(ev).await;
    }

    async fn paid(&self, who: &str, path: &str) -> Value {
        let (s, v) = self.call(who, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }
}

fn payment(total: f64, status: &str, refunded: f64) -> Value {
    json!({ "reference": "PAY-1", "customerEmail": "Member@acme.com", "description": "Yoga class", "method": "upi", "total": total,
        "status": status, "refundedAmount": refunded, "paidAt": "2026-12-09T08:00:00Z", "notes": "For Finance only" })
}

#[tokio::test]
async fn totals_follow_finance_whatever_the_order_of_its_news() {
    let w = world().await;
    let v = w.paid(&w.owner, PATH).await;
    assert_eq!(
        (&v["paid"], &v["items"]),
        (&json!({ "count": 0, "total": 0.0 }), &json!([]))
    );

    // The refund is heard before the payment it is for.
    w.finance(
        ORG,
        "updated",
        "p1",
        "12:00:00",
        payment(100.0, "partially-refunded", 30.5),
    )
    .await;
    w.finance(
        ORG,
        "created",
        "p1",
        "10:00:00",
        payment(100.0, "success", 0.0),
    )
    .await;
    w.finance(
        ORG,
        "created",
        "p2",
        "10:00:00",
        payment(50.0, "success", 0.0),
    )
    .await;
    w.finance(
        ORG,
        "created",
        "p3",
        "10:00:00",
        payment(70.0, "failed", 0.0),
    )
    .await;
    let v = w.paid(&w.owner, PATH).await;
    assert_eq!(v["paid"], json!({ "count": 2, "total": 150.0 }));
    assert_eq!(v["refunded"], json!({ "count": 1, "total": 30.5 }));
    assert_eq!((&v["kept"], &v["total"]), (&json!(119.5), &json!(3)));
    assert!(!v.to_string().contains("For Finance only"), "{v}");
    let page = w
        .paid(&w.owner, &format!("{PATH}?page=2&pageSize=10"))
        .await;
    assert_eq!((&page["items"], &page["total"]), (&json!([]), &json!(3)));

    // A deleted payment is gone, also when older news comes after it, until it is brought back.
    w.finance(
        ORG,
        "deleted",
        "p2",
        "13:00:00",
        payment(50.0, "success", 0.0),
    )
    .await;
    w.finance(
        ORG,
        "updated",
        "p2",
        "12:30:00",
        payment(55.0, "success", 0.0),
    )
    .await;
    let v = w.paid(&w.owner, PATH).await;
    assert_eq!(v["paid"], json!({ "count": 1, "total": 100.0 }));
    w.finance(
        ORG,
        "restored",
        "p2",
        "14:00:00",
        payment(50.0, "success", 0.0),
    )
    .await;
    let v = w.paid(&w.owner, PATH).await;
    assert_eq!(v["paid"], json!({ "count": 2, "total": 150.0 }));

    // Another portal cannot write payments.
    let data = json!({ "id": "p9", "title": "p9", "values": payment(999.0, "success", 0.0) });
    let kind = "finance.payments.created";
    w.h.send(Envelope::new(kind, "crm", ORG, "x@acme.com", 0, data))
        .await;
    assert_eq!(w.paid(&w.owner, PATH).await["total"], 3);
    w.h.drop().await;
}

#[tokio::test]
async fn only_the_person_and_who_manages_them_see_it() {
    let w = world().await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "boss@other.com",
        "owner",
        &["admin"],
        1,
    ))
    .await;
    w.finance(
        ORG,
        "created",
        "p1",
        "10:00:00",
        payment(100.0, "success", 0.0),
    )
    .await;
    // The same address and the same id in another organization are another payment.
    w.finance(
        "other",
        "created",
        "p1",
        "11:00:00",
        payment(7.0, "success", 0.0),
    )
    .await;
    for who in [&w.owner, &w.admin, &w.member] {
        assert_eq!(w.paid(who, PATH).await["paid"]["total"], 100.0);
    }
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            "/members/owner@acme.com/payments",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let boss = sso("boss@other.com", false);
    let (s, _) = w.call(&boss, Method::GET, PATH, None).await;
    assert_ne!(s, StatusCode::OK, "not their organization");
    let theirs = "/api/o/other/admin/members/member@acme.com/payments";
    let (s, v) = w.h.call(Method::GET, theirs, None, Some(&boss)).await;
    assert_eq!((s, &v["paid"]["total"]), (StatusCode::OK, &json!(7.0)));

    // An admin limited to a place sees nobody from elsewhere.
    let (place, _) = w
        .seed(
            "locations",
            "owner@acme.com",
            json!({ "name": "Pune", "city": "Pune", "type": "head-office" }),
        )
        .await;
    let limit = json!({ "places": [place], "reason": "Looks after Pune" });
    let (s, v) = w
        .call(
            &w.owner,
            Method::PUT,
            "/members/admin@acme.com/places",
            Some(limit),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = w.call(&w.admin, Method::GET, PATH, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn payments_follow_a_person_to_a_new_address() {
    let w = world().await;
    w.finance(
        ORG,
        "created",
        "p1",
        "10:00:00",
        payment(100.0, "success", 0.0),
    )
    .await;
    let to = "asha@acme.com";
    w.h.send(member_event(ORG, to, "member", &["admin"], 1))
        .await;
    let moved = json!({ "org": ORG, "from": "member@acme.com", "to": to });
    let kind = "superadmin.member.email-changed";
    w.h.send(Envelope::new(
        kind,
        "superadmin",
        "",
        "root@dashapp.cloud",
        0,
        moved,
    ))
    .await;
    // Finance still has the old address on it.
    w.finance(
        ORG,
        "updated",
        "p1",
        "12:00:00",
        payment(100.0, "refunded", 100.0),
    )
    .await;
    let v = w.paid(&w.owner, "/members/asha@acme.com/payments").await;
    assert_eq!(
        (&v["paid"]["total"], &v["kept"]),
        (&json!(100.0), &json!(0.0))
    );
    assert_eq!(w.paid(&w.owner, PATH).await["total"], 0);
    w.h.drop().await;
}
