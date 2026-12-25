//! Suppliers at their own page: who gets in, what they see, confirming an order, and invoices up to the payment in Finance.

use super::*;
use axum::body::Body;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::sync::atomic::{AtomicU32, Ordering};

const IDA: &str = "ida@farm.test";
const PDF: &[u8] = b"%PDF-1.7\nInvoice";
const PUBLIC: &str = "/api/public/inventory/acme";

/// Another address each time, so that the limits by address stay out of the way.
fn somebody() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("10.9.{}.{}", n / 250, n % 250 + 1)
}

impl World {
    async fn ask(&self, cookie: &str, path: &str, body: Option<Value>) -> Said {
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let ip = somebody();
        let headers = [("x-real-ip", ip.as_str()), ("cookie", cookie)];
        let path = format!("{PUBLIC}{path}");
        self.h.call_with(method, &path, body, None, &headers).await
    }

    async fn invited(&self, supplier: &str, name: &str, email: &str) -> String {
        let body = json!({ "name": name, "email": email });
        id(&ok(self
            .post(BOSS, &format!("suppliers/{supplier}/contacts"), body)
            .await))
    }

    /// The code of the newest email to an address.
    async fn code(&self, email: &str) -> String {
        ok(self.ask("", "/code", Some(json!({ "email": email }))).await);
        let all = self.all("notices").await;
        let last = all
            .iter()
            .rfind(|n| n.s("kind") == "code" && n.s("email") == email);
        last.unwrap().s("body")[..6].to_owned()
    }

    async fn signed(&self, email: &str) -> String {
        let code = self.code(email).await;
        let body = Body::from(json!({ "email": email, "code": code }).to_string());
        let path = format!("{PUBLIC}/verify");
        let kind = Some("application/json");
        let res = self.h.raw(Method::POST, &path, body, kind, None).await;
        assert_eq!(res.status(), 200);
        let line = res.headers()["set-cookie"].to_str().unwrap().to_owned();
        for part in [
            "HttpOnly",
            "Secure",
            "SameSite=Strict",
            "Path=/api/public/inventory/acme;",
        ] {
            assert!(line.contains(part), "{line}");
        }
        line.split(';').next().unwrap().to_owned()
    }

    /// An order of ten kilograms of rice at 50; sent when `sent`.
    async fn ordered(&self, sent: bool, more: Value) -> String {
        let mut ask = json!({ "supplier": self.farm, "lines": [{ "item": self.rice, "quantity": 10, "price": 50 }] });
        ask.as_object_mut().unwrap().extend(vals(more));
        let order = id(&ok(self.post(HAND, "orders", ask).await)["order"]);
        if sent {
            ok(self
                .post(BOSS, &format!("orders/{order}/send"), json!({}))
                .await);
        }
        order
    }

    async fn came(&self, order: &str) {
        let page = self.get(&format!("orders/{order}")).await;
        let line = json!({ "line": page["lines"][0]["id"], "quantity": 10 });
        let body = json!({ "lines": [line] });
        ok(self
            .post(HAND, &format!("orders/{order}/receive"), body)
            .await);
    }

    async fn sends(&self, cookie: &str, order: &str, number: &str, amount: f64) -> Said {
        let body = bill(json!({ "number": number, "amount": amount }));
        self.ask(cookie, &format!("/orders/{order}/invoices"), Some(body))
            .await
    }

    async fn files_one(&self, cookie: &str, order: &str, number: &str, amount: f64) -> String {
        ok(self.sends(cookie, order, number, amount).await);
        let all = self.all("supplier-invoices").await;
        all.iter()
            .find(|i| i.s("number") == number)
            .unwrap()
            .id
            .clone()
    }

    async fn decide(&self, invoice: &str, what: &str, body: Value) -> Said {
        self.post(BOSS, &format!("invoices/{invoice}/{what}"), body)
            .await
    }

    /// Finance paid the expense it made of a record here.
    async fn paid(&self, record: &str, amount: f64) {
        let v = json!({ "status": "paid", "amount": amount, "paidOn": "2030-01-05", "paymentReference": "UTR7" });
        let data = json!({ "id": "e1", "title": "x", "values": v, "changed": ["status"], "source": format!("inventory.{record}") });
        let ev = Envelope::new(
            "finance.expenses.updated",
            "finance",
            ORG,
            "cfo@acme.test",
            0,
            data,
        );
        self.h.send(ev).await;
    }

    /// The status of an invoice and what books it, and what books its order with what is invoiced of that.
    async fn books(&self, invoice: &str) -> (String, String, String, f64) {
        let i = self.one("supplier-invoices", invoice).await;
        let o = self.one("purchase-orders", i.s("order")).await;
        (
            i.s("status").to_owned(),
            i.s("booked").to_owned(),
            o.s("booked").to_owned(),
            o.f("billed"),
        )
    }
}

fn bill(more: Value) -> Value {
    let mut b = json!({ "date": "2030-01-01", "file": { "name": "invoice.pdf", "data": STANDARD.encode(PDF) } });
    b.as_object_mut().unwrap().extend(vals(more));
    b
}

fn said(a: &str, b: &str, c: &str, billed: f64) -> (String, String, String, f64) {
    (a.into(), b.into(), c.into(), billed)
}

#[tokio::test(flavor = "multi_thread")]
async fn suppliers_sign_in_and_see_only_their_own() {
    let w = World::new().await;
    let mill = w
        .make("suppliers", json!({ "name": "Mill", "active": true }))
        .await;
    let at = format!("suppliers/{}/contacts", w.farm);
    let ida = json!({ "name": "Ida", "email": " Ida@Farm.test " });
    assert_eq!(w.post(HAND, &at, ida.clone()).await.0, 403);
    field(&w.post(BOSS, &at, json!({ "email": IDA })).await, "name");
    field(
        &w.post(BOSS, &at, json!({ "name": "Ida", "email": "x" }))
            .await,
        "email",
    );
    let contact = id(&ok(w.post(BOSS, &at, ida.clone()).await));
    field(&w.post(BOSS, &at, ida).await, "email");
    let letter = w.all("notices").await.pop().unwrap();
    assert_eq!((letter.s("kind"), letter.s("email")), ("invite", IDA));
    assert!(letter.s("body").contains("/s/acme"), "{}", letter.s("body"));
    ok(
        w.post(BOSS, &format!("contacts/{contact}/invite"), json!({}))
            .await,
    );

    // Nobody learns who is invited, and only a good code lets somebody in.
    assert!(ok(w.ask("", "", None).await)["name"].is_string());
    assert_eq!(w.ask("", "/me", None).await.0, 401);
    let letters = w.all("notices").await.len();
    let stranger = json!({ "email": "eve@evil.test" });
    assert_eq!(
        ok(w.ask("", "/code", Some(stranger)).await),
        json!({ "sent": true })
    );
    assert_eq!(w.all("notices").await.len(), letters);
    field(
        &w.ask("", "/code", Some(json!({ "email": "x" }))).await,
        "email",
    );
    let code = w.code(IDA).await;
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let try_it = |email: &str, code: &str| Some(json!({ "email": email, "code": code }));
    field(&w.ask("", "/verify", try_it(IDA, wrong)).await, "code");
    ok(w.ask("", "/verify", try_it(IDA, &code)).await);
    field(&w.ask("", "/verify", try_it(IDA, &code)).await, "code");
    let cookie = w.signed(IDA).await;
    assert_eq!(
        w.one("supplier-contacts", &contact).await.s("status"),
        "active"
    );

    // Their own orders, once they were sent. The mail says where they are.
    let draft = w.ordered(false, json!({})).await;
    let order = w.ordered(true, json!({ "note": "Ring twice" })).await;
    let mail = w.all("notices").await.pop().unwrap();
    assert!(
        mail.s("body").contains("confirm it here: "),
        "{}",
        mail.s("body")
    );
    let ask = json!({ "supplier": mill, "lines": [{ "item": w.rice, "quantity": 1 }] });
    let other = id(&ok(w.post(HAND, "orders", ask).await)["order"]);
    ok(w.post(BOSS, &format!("orders/{other}/send"), json!({}))
        .await);
    let me = ok(w.ask(&cookie, "/me", None).await);
    assert_eq!(
        (&me["name"], &me["supplier"]),
        (&json!("Ida"), &json!("Farm"))
    );
    let seen = me["orders"].as_array().unwrap();
    assert_eq!((seen.len(), &seen[0]["id"]), (1, &json!(order)));
    for hidden in [&draft, &other] {
        assert_eq!(
            w.ask(&cookie, &format!("/orders/{hidden}"), None).await.0,
            404
        );
        assert_eq!(
            w.ask(
                &cookie,
                &format!("/orders/{hidden}/confirm"),
                Some(json!({}))
            )
            .await
            .0,
            404
        );
        assert_eq!(w.sends(&cookie, hidden, "X", 1.0).await.0, 404);
    }
    let page = ok(w.ask(&cookie, &format!("/orders/{order}"), None).await);
    assert_eq!(page["order"]["place"], "Shop, 1 Hill Road");
    assert_eq!(page["lines"][0]["quantity"], 10.0);
    assert!(
        page["order"].get("received").is_none(),
        "what it is worth here is ours"
    );

    // They confirm it, and may change the day.
    let confirm = format!("/orders/{order}/confirm");
    field(
        &w.ask(
            &cookie,
            &confirm,
            Some(json!({ "expectedOn": "2020-01-01" })),
        )
        .await,
        "expectedOn",
    );
    field(
        &w.ask(&cookie, &confirm, Some(json!({ "note": "x".repeat(2001) })))
            .await,
        "note",
    );
    ok(w.ask(&cookie, &confirm, Some(json!({}))).await);
    let yes = json!({ "expectedOn": "2099-01-02", "note": "By van" });
    ok(w.ask(&cookie, &confirm, Some(yes)).await);
    let o = w.one("purchase-orders", &order).await;
    assert_eq!(
        (
            o.s("confirmedBy"),
            o.s("promisedOn"),
            o.s("supplierNote"),
            o.s("confirmedAt").is_empty()
        ),
        ("Ida (ida@farm.test)", "2099-01-02", "By van", false)
    );
    w.came(&order).await;
    assert_eq!(w.ask(&cookie, &confirm, Some(json!({}))).await.0, 409);

    // Another supplier's person sees nothing of it, and one address is one supplier's.
    w.invited(&mill, "Bo", "bo@mill.test").await;
    let bo = w.signed("bo@mill.test").await;
    assert_eq!(w.ask(&bo, &format!("/orders/{order}"), None).await.0, 404);
    let same = json!({ "name": "Ida", "email": IDA });
    field(
        &w.post(BOSS, &format!("suppliers/{mill}/contacts"), same)
            .await,
        "email",
    );

    // Signing out ends one session, taking them off ends all at once.
    let second = w.signed(IDA).await;
    ok(w.ask(&second, "/logout", Some(json!({}))).await);
    ok(w.ask("", "/logout", Some(json!({}))).await);
    assert_eq!(w.ask(&second, "/me", None).await.0, 401);
    ok(w.ask(&cookie, "/me", None).await);
    let off = format!("contacts/{contact}/remove");
    assert_eq!(w.post(HAND, &off, json!({})).await.0, 403);
    let code = w.code(IDA).await;
    ok(w.post(BOSS, &off, json!({})).await);
    assert_eq!(w.ask(&cookie, "/me", None).await.0, 401);
    field(&w.ask("", "/verify", try_it(IDA, &code)).await, "code");
    assert_eq!(
        w.post(BOSS, &format!("contacts/{contact}/invite"), json!({}))
            .await
            .0,
        409
    );
    // Invited again they start anew, here at another supplier.
    assert_eq!(w.invited(&mill, "Ida", IDA).await, contact);
    assert_eq!(w.ask(&cookie, "/me", None).await.0, 401);
    let fresh = w.signed(IDA).await;
    assert_eq!(ok(w.ask(&fresh, "/me", None).await)["supplier"], "Mill");
    // A supplier who is no longer in use lets nobody in.
    let now = w.one("suppliers", &mill).await;
    let v = json!({ "values": { "name": "Mill", "active": false }, "version": now.version });
    ok(w.call(BOSS, Method::PUT, &format!("m/suppliers/{mill}"), v)
        .await);
    assert_eq!(w.ask(&fresh, "/me", None).await.0, 401);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invoice_is_filed_and_decided() {
    let w = World::new().await;
    w.invited(&w.farm, "Ida", IDA).await;
    let ida = w.signed(IDA).await;
    let order = w.ordered(true, json!({})).await;
    let at = format!("/orders/{order}/invoices");
    for (wrong, name) in [
        (json!({ "amount": 5 }), "number"),
        (json!({ "number": "7", "amount": 0 }), "amount"),
        (json!({ "number": "7", "amount": 5, "tax": 5 }), "tax"),
        (
            json!({ "number": "7", "amount": 5, "date": "soon" }),
            "date",
        ),
        (
            json!({ "number": "7", "amount": 5, "dueOn": "2029-12-31" }),
            "dueOn",
        ),
        (
            json!({ "number": "7", "amount": 5, "note": "x".repeat(2001) }),
            "note",
        ),
        (
            json!({ "number": "7", "amount": 5, "file": { "name": "a", "data": "" } }),
            "file",
        ),
        (
            json!({ "number": "7", "amount": 5, "file": { "name": "a.txt", "data": STANDARD.encode("hello") } }),
            "file",
        ),
        (
            json!({ "number": "7", "amount": 5, "file": { "name": "a.pdf", "data": STANDARD.encode(vec![b'%'; 11 << 20]) } }),
            "file",
        ),
    ] {
        field(&w.ask(&ida, &at, Some(bill(wrong))).await, name);
    }
    let sent = bill(
        json!({ "number": "inv-7", "amount": 590, "tax": 90, "dueOn": "2030-01-31", "note": "Thanks" }),
    );
    let page = ok(w.ask(&ida, &at, Some(sent)).await);
    assert_eq!(
        (&page["invoices"][0]["number"], &page["invoices"][0]["file"]),
        (&json!("INV-7"), &json!("invoice.pdf"))
    );
    // The same number once, on whatever order, also in small letters.
    let next = w.ordered(true, json!({})).await;
    field(&w.sends(&ida, &next, " inv-7", 5.0).await, "number");
    let first = w.all("supplier-invoices").await.pop().unwrap();
    assert_eq!(
        (first.s("sentBy"), first.f("worth"), first.f("tax")),
        ("Ida", 590.0, 90.0)
    );

    // Only theirs opens; the team has the file too.
    let mill = w
        .make("suppliers", json!({ "name": "Mill", "active": true }))
        .await;
    w.invited(&mill, "Bo", "bo@mill.test").await;
    let bo = w.signed("bo@mill.test").await;
    let file = format!("{PUBLIC}/invoices/{}/file", first.id);
    let load = async |cookie: &str| {
        let headers = [("cookie", cookie)];
        w.h.with_headers(Method::GET, &file, Body::empty(), &headers)
            .await
    };
    assert_eq!(load(&ida).await, (StatusCode::OK, PDF.to_vec()));
    assert_eq!(load(&bo).await.0, 404);
    let kept = first.values["file"]["id"].as_str().unwrap();
    assert_eq!(
        w.call(BOSS, Method::GET, &format!("files/{kept}"), json!({}))
            .await
            .0,
        200
    );

    // Turned down with a reason they get by email; the corrected one takes its place.
    let no = json!({ "reason": "The tax is wrong." });
    assert_eq!(
        w.post(HAND, &format!("invoices/{}/reject", first.id), no.clone())
            .await
            .0,
        403
    );
    assert_eq!(
        w.post(HAND, &format!("invoices/{}/approve", first.id), json!({}))
            .await
            .0,
        403
    );
    field(
        &w.decide(&first.id, "reject", json!({ "reason": " " }))
            .await,
        "reason",
    );
    ok(w.decide(&first.id, "reject", no).await);
    assert_eq!(w.decide(&first.id, "approve", json!({})).await.0, 409);
    let mail = w.all("notices").await.pop().unwrap();
    assert_eq!((mail.s("kind"), mail.s("email")), ("invoice", IDA));
    assert!(mail.s("body").starts_with("The tax is wrong."));
    let seen = ok(w.ask(&ida, "/me", None).await);
    assert_eq!(seen["invoices"][0]["reason"], "The tax is wrong.");
    ok(w.sends(&ida, &order, "INV-7", 500.0).await);
    let now = w.all("supplier-invoices").await.pop().unwrap();
    assert_eq!(
        (
            now.id == first.id,
            now.s("status"),
            now.s("reason"),
            now.f("amount")
        ),
        (true, "submitted", "", 500.0)
    );
    // A cancelled order: nothing can be sent for it, and what was sent cannot be approved.
    ok(w.post(BOSS, &format!("orders/{order}/cancel"), json!({}))
        .await);
    assert_eq!(w.sends(&ida, &order, "8", 1.0).await.0, 409);
    assert_eq!(w.decide(&now.id, "approve", json!({})).await.0, 409);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn money_is_booked_and_paid_once() {
    let w = World::new().await;
    w.invited(&w.farm, "Ida", IDA).await;
    let ida = w.signed(IDA).await;

    // The invoice first: Finance books it, and not the goods as well.
    let order = w.ordered(true, json!({})).await;
    let a = w.files_one(&ida, &order, "A", 500.0).await;
    ok(w.decide(&a, "approve", json!({})).await);
    assert_eq!(
        w.books(&a).await,
        said("approved", "invoice", "invoices", 0.0)
    );
    assert_eq!(
        w.post(BOSS, &format!("orders/{order}/cancel"), json!({}))
            .await
            .0,
        409
    );
    w.came(&order).await;
    let o = w.one("purchase-orders", &order).await;
    assert_eq!(
        (o.s("status"), o.s("booked"), o.s("bill")),
        ("received", "invoices", "A")
    );
    w.paid(&format!("supplier-invoices:{a}"), 500.0).await;
    let done = ok(w.ask(&ida, "/me", None).await)["invoices"][0].clone();
    assert_eq!(
        (&done["status"], &done["paidOn"], &done["reference"]),
        (&json!("paid"), &json!("2030-01-05"), &json!("UTR7"))
    );

    // The goods first: their invoices take the expense over, together, and are paid with it.
    let order = w.ordered(true, json!({})).await;
    w.came(&order).await;
    assert_eq!(w.one("purchase-orders", &order).await.s("booked"), "order");
    let b = w.files_one(&ida, &order, "B", 300.0).await;
    let c = w.files_one(&ida, &order, "C", 210.0).await;
    ok(w.decide(&b, "approve", json!({})).await);
    ok(w.decide(&c, "approve", json!({})).await);
    assert_eq!(w.books(&c).await, said("approved", "order", "order", 510.0));
    w.paid(&format!("purchase-orders:{order}"), 510.0).await;
    w.paid(&format!("purchase-orders:{order}"), 1.0).await;
    for i in [&b, &c] {
        assert_eq!(w.books(i).await.0, "paid");
    }
    assert_eq!(w.one("purchase-orders", &order).await.f("paid"), 510.0);
    // One more after that is a new expense.
    let d = w.files_one(&ida, &order, "D", 40.0).await;
    ok(w.decide(&d, "approve", json!({})).await);
    assert_eq!(
        w.books(&d).await,
        said("approved", "invoice", "order", 510.0)
    );

    // Goods that Finance paid already: an invoice of that much is paid, a larger one is not taken.
    let order = w.ordered(true, json!({})).await;
    w.came(&order).await;
    w.paid(&format!("purchase-orders:{order}"), 500.0).await;
    let more = w.files_one(&ida, &order, "E", 600.0).await;
    assert_eq!(w.decide(&more, "approve", json!({})).await.0, 409);
    let same = w.files_one(&ida, &order, "F", 500.0).await;
    ok(w.decide(&same, "approve", json!({})).await);
    assert_eq!(w.books(&same).await, said("paid", "order", "order", 500.0));

    // Other expenses of Finance change nothing here.
    w.paid("suppliers:x", 1.0).await;
    w.paid("purchase-orders:x", 1.0).await;
    w.paid(&format!("supplier-invoices:{more}"), 1.0).await;
    assert_eq!(w.books(&more).await.0, "submitted");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn orders_have_tax_and_a_currency_and_wait_for_suppliers_on_hold() {
    let w = World::new().await;
    let line = json!({ "item": w.rice, "quantity": 10, "price": 2, "tax": 18 });
    let of = |more: Value| {
        let mut o = json!({ "supplier": w.farm, "lines": [line.clone()] });
        o.as_object_mut().unwrap().extend(vals(more));
        o
    };
    field(
        &w.post(HAND, "orders", of(json!({ "currency": "dollars" })))
            .await,
        "currency",
    );
    field(
        &w.post(HAND, "orders", of(json!({ "currency": "USD" })))
            .await,
        "rate",
    );
    let taxed = json!({ "lines": [{ "item": w.rice, "quantity": 1, "tax": 101 }] });
    field(&w.post(HAND, "orders", of(taxed)).await, "lines");
    let own = ok(w.post(HAND, "orders", of(json!({}))).await);
    let v = &own["order"]["values"];
    assert_eq!(
        (&v["currency"], &v["rate"], &v["tax"]),
        (&json!("INR"), &json!(1), &json!(3.6))
    );

    // Stock and Finance are in the organization's own currency; a price not written comes from the cost.
    let page = ok(w
        .post(HAND, "orders", of(json!({ "currency": "usd", "rate": 80 })))
        .await);
    let v = &page["order"]["values"];
    assert_eq!(
        (&v["total"], &v["tax"], &v["currency"]),
        (&json!(23.6), &json!(3.6), &json!("USD"))
    );
    let bare =
        json!({ "currency": "USD", "rate": 80, "lines": [{ "item": w.rice, "quantity": 1 }] });
    let cheap = ok(w.post(HAND, "orders", of(bare)).await);
    assert_eq!(cheap["lines"][0]["values"]["price"], 0.5);
    let order = id(&page["order"]);
    ok(w.post(BOSS, &format!("orders/{order}/send"), json!({}))
        .await);
    w.came(&order).await;
    assert_eq!(w.rice().await, (10.0, 160.0, 1600.0, false));
    assert_eq!(w.one("purchase-orders", &order).await.f("received"), 1888.0);

    // On hold: no new order, no draft goes out, and what runs low waits.
    let draft = id(&own["order"]);
    let now = w.one("suppliers", &w.farm).await;
    let v = json!({ "values": { "name": "Farm", "code": "F-1", "onHold": true, "active": true }, "version": now.version });
    ok(
        w.call(BOSS, Method::PUT, &format!("m/suppliers/{}", w.farm), v)
            .await,
    );
    field(&w.post(HAND, "orders", of(json!({}))).await, "supplier");
    field(
        &w.post(BOSS, &format!("orders/{draft}/send"), json!({}))
            .await,
        "supplier",
    );
    ok(w.post(BOSS, &format!("orders/{draft}/cancel"), json!({}))
        .await);
    ok(w.post(
        BOSS,
        &format!("orders/{}/cancel", id(&cheap["order"])),
        json!({}),
    )
    .await);
    ok(w.moved("used", 8.0, json!({})).await);
    assert_eq!(w.post(HAND, "orders/refill", json!({})).await.0, 409);
    field(
        &w.save("suppliers", json!({ "name": "Twin", "code": "F-1" }))
            .await,
        "code",
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ai_apps_invite_and_decide() {
    let w = World::new().await;
    let mut mcp = w.h.mcp().await;
    let with = |mut v: Value| {
        v.as_object_mut().unwrap().extend(vals(
            json!({ "org": ORG, "reason": "Asked by the owner", "confirm": true }),
        ));
        v
    };
    let who = json!({ "supplier": w.farm, "person": { "name": "Ida", "email": IDA } });
    let made = mcp
        .call("inventory_invite_supplier", with(who))
        .await
        .unwrap();
    let ida = w.signed(IDA).await;
    let order = w.ordered(true, json!({})).await;
    let a = w.files_one(&ida, &order, "A", 5.0).await;
    let no = json!({ "id": a, "why": "Too little." });
    let i = mcp
        .call("inventory_reject_invoice", with(no))
        .await
        .unwrap();
    assert_eq!(i["values"]["status"], "rejected");
    let b = w.files_one(&ida, &order, "B", 5.0).await;
    let i = mcp
        .call("inventory_approve_invoice", with(json!({ "id": b })))
        .await
        .unwrap();
    assert_eq!(i["values"]["status"], "approved");
    let out = json!({ "id": made["id"] });
    mcp.call("inventory_remove_supplier_contact", with(out))
        .await
        .unwrap();
    assert_eq!(w.ask(&ida, "/me", None).await.0, 401);
    w.h.drop().await;
}
