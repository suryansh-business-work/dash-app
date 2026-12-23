//! A seller's bank account: kept without its number and checked by Integrations (`bank.verify`).

use super::tools::Tools;
use super::*;
use crate::vendors::bank::LINE;
use portal_engine::asks::serve;

const SOFIA: &str = "sofia@acme.com";

fn account(holder: &str) -> Value {
    json!({ "holder": holder, "bank": "City Bank", "code": "citi 0001234", "number": "1234 5678 9012" })
}

#[tokio::test]
async fn a_seller_bank_account_is_checked_and_its_number_not_kept() {
    let w = shop().await;
    let (cookie, id) = w.seller(SOFIA, "Zed Ceramics").await;
    let (s, v) = w.call(&cookie, Method::GET, "/seller/bank", None).await;
    assert_eq!((s, v), (OK, Value::Null));
    for (body, field) in [
        (
            json!({ "holder": " ", "code": "CITI0001", "number": "12345678" }),
            "holder",
        ),
        (
            json!({ "holder": "Sofia", "code": "C-1", "number": "12345678" }),
            "code",
        ),
        (
            json!({ "holder": "Sofia", "code": "CITI0001", "number": "12" }),
            "number",
        ),
    ] {
        let (s, v) = w
            .call(&cookie, Method::PUT, "/seller/bank", Some(body))
            .await;
        assert_eq!(s, INVALID, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }

    let said = |v: &Value| {
        assert_eq!(v["kind"], "bank.verify");
        assert_eq!(v["args"]["number"], "123456789012");
        Ok(json!({ "status": "verified", "registeredName": "SOFIA ZED" }))
    };
    let put = w.call(
        &cookie,
        Method::PUT,
        "/seller/bank",
        Some(account("Sofia Zed")),
    );
    let ((s, v), asked) = serve(&LINE, &w.h, ORG, put, said).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (&v["status"], &v["last4"], &v["code"], &v["registeredName"]),
        (
            &json!("verified"),
            &json!("9012"),
            &json!("CITI0001234"),
            &json!("SOFIA ZED")
        )
    );
    assert!(v["checkedAt"].is_string(), "{v}");
    let kept =
        w.h.records
            .db
            .collection::<Document>("_shop_vendor_banks")
            .find_one(doc! { "vendor": &id })
            .await
            .unwrap()
            .unwrap();
    assert!(!format!("{kept:?}").contains("123456789012"), "{kept:?}");

    // Staff read it and check another account; a name the bank does not have is told, a refusal says why.
    let path = format!("/vendors/{id}/bank");
    assert_eq!(w.get(&path).await["holder"], json!("Sofia Zed"));
    let (s, _) = w
        .call(&w.member, Method::PUT, &path, Some(account("Sofia")))
        .await;
    assert_eq!(s, FORBIDDEN);
    let put = w.call(&w.owner, Method::PUT, &path, Some(account("Sofia Zed")));
    let ((_, v), _) = serve(&LINE, &w.h, ORG, put, |_| {
        Ok(json!({ "verified": true, "registeredName": "B KUMAR" }))
    })
    .await;
    assert_eq!(v["status"], json!("mismatch"));
    assert!(v["note"].as_str().unwrap().contains("B KUMAR"), "{v}");
    let put = w.call(&w.owner, Method::PUT, &path, Some(account("Sofia Zed")));
    let ((_, v), _) = serve(&LINE, &w.h, ORG, put, |_| {
        Err("This kind of work is not allowed for ecomm.".into())
    })
    .await;
    assert_eq!(
        (&v["status"], &v["note"]),
        (
            &json!("unchecked"),
            &json!("This kind of work is not allowed for ecomm.")
        )
    );
    let (s, _) = w
        .call(&w.owner, Method::GET, "/vendors/nobody/bank", None)
        .await;
    assert_eq!(s, NOT_FOUND);

    // The tools read and check it too.
    let mut t = Tools(w.h.mcp().await);
    assert_eq!(
        t.read("get_seller_bank", json!({ "id": id })).await["status"],
        json!("unchecked")
    );
    let mut args = account("Sofia Zed");
    args["id"] = json!(id);
    let check = t.confirmed("check_seller_bank", args);
    let (v, _) = serve(&LINE, &w.h, ORG, check, |_| {
        Ok(json!({ "status": "verified" }))
    })
    .await;
    assert_eq!(v["status"], json!("verified"));
}
