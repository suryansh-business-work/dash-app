//! Who a customer is to the Marketing portal's pop-ups: a text of this portal that is the same on all their phones, so a
//! pop-up they closed on one stays closed on the others. It leads to nobody: Marketing gets no id, phone or name.

use crate::public::{Answer, LOOK, customer};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use portal_engine::customer::fingerprint;
use portal_engine::http::AppState;
use serde_json::json;

pub fn router() -> axum::Router<AppState> {
    let at = "/public/customers/{org}/me/visitor";
    axum::Router::new().route(at, get(visitor))
}

async fn visitor(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let c = customer(&st, &h, &org, LOOK).await?;
    let text = fingerprint(&format!("popups/{org}/{}", c.id));
    Ok(Json(json!({ "visitor": &text[..32] })))
}

#[cfg(test)]
mod tests {
    use crate::tests::{World, ok};
    use axum::http::Method;
    use serde_json::{Value, json};

    #[tokio::test(flavor = "multi_thread")]
    async fn a_customer_is_the_same_visitor_on_every_phone() {
        let w = World::new().await;
        let visitor = async |phone: &str, name: &str| {
            let key = w.sign_in(phone, name).await["session"].clone();
            let said = w
                .app(Method::GET, "/me/visitor", json!({}), key.as_str().unwrap())
                .await;
            ok(said)["visitor"].clone()
        };
        let ida: Value = visitor("9876543210", "Ida").await;
        assert_eq!(ida.as_str().unwrap().len(), 32);
        assert_eq!(visitor("9876543210", "").await, ida);
        assert_ne!(visitor("9000000001", "Ben").await, ida);
        let nobody = w.app(Method::GET, "/me/visitor", json!({}), "x").await;
        assert_eq!(nobody.0, 401);
        w.h.drop().await;
    }
}
