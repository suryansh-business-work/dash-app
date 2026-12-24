//! An order once more: what can still be bought goes in the cart, and the app says what is no longer there.

use super::orders::shown;
use super::{Shop, rows, word};
use crate::bags::{self, Piece};
use crate::store::account::signed;
use crate::store::checkout::{self, Cart};
use crate::store::{Answer, read};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use dashapp_sdui::ui::{banner, button, card, column, text};
use dashapp_sdui::{Action, Node, Screen, tone};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Form {
    /// The number of an own order.
    order: String,
}

/// What is still there of an order.
#[derive(Default)]
struct Left {
    /// Variants and how many of each can be bought.
    lines: Vec<(String, i64)>,
    /// What is gone, sold out, or not there as often as it was ordered.
    missing: Vec<String>,
}

impl Left {
    /// Looks at one line: `now` is how the shop has it today.
    fn take(&mut self, title: &str, now: &Value) {
        let of = |key: &str| now[key].as_i64().unwrap_or(0);
        let (wanted, least, most) = (of("quantity"), of("least"), of("most"));
        if now["gone"] == true {
            self.missing
                .push(format!("{title}: no longer in the shop."));
        } else if most < least || most < 1 {
            self.missing.push(format!("{title}: sold out."));
        } else {
            let n = wanted.clamp(least, most);
            if n < wanted {
                self.missing
                    .push(format!("{title}: only {n} of {wanted} can be ordered."));
            }
            self.lines.push((word(now, "variant").to_owned(), n));
        }
    }
}

/// What is left of an own order today.
async fn left(shop: &Shop<'_>, number: &str) -> ApiResult<Left> {
    let o = shown(shop, number).await?;
    let ordered = rows(&o, "lines");
    let wanted = ordered.iter().map(|l| {
        let n = l["quantity"].as_i64().unwrap_or(1);
        (word(l, "variant").to_owned(), n)
    });
    let mut cart = Cart::of(wanted.collect(), String::new());
    let (records, who) = (shop.records, Some(&shop.who));
    let now = checkout::work_out(records, shop.org, &shop.settings, &mut cart, who).await?;
    let mut out = Left::default();
    for (l, now) in ordered.iter().zip(rows(&now, "lines")) {
        out.take(word(l, "title"), now);
    }
    Ok(out)
}

/// The button on an order.
pub fn press(shop: &Shop<'_>, number: &Value) -> Node {
    let body = json!({ "order": number });
    let then = vec![Action::navigate("$event.route")];
    let send = Action::send("POST", shop.url("me/again"), body, "order", then);
    button("Order again", "secondary", vec![send]).set("busy", "order.busy")
}

/// Puts what is left of an order in the cart. The answer's `route` is the cart, or the screen that says what is missing.
pub async fn put(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (settings, who) = signed(&st, &h, &org).await?;
    let shop = Shop::new(&st, &org, settings, who);
    let f: Form = read(body)?;
    let found = left(&shop, &f.order).await?;
    let pieces = found.lines.iter().map(|(v, n)| Piece::new(v, *n));
    let join = bags::Step::Join {
        lines: pieces.collect(),
    };
    bags::step(shop.records, shop.org, shop.who.id(), &join).await?;
    let route = if found.missing.is_empty() {
        "cart".to_owned()
    } else {
        format!("again/{}", f.order)
    };
    Ok(Json(json!({ "ok": true, "route": route })))
}

/// What is missing of an order that was put in the cart again.
pub async fn missing(shop: &Shop<'_>, number: &str) -> ApiResult<Screen> {
    let found = left(shop, number).await?;
    let some = !found.lines.is_empty();
    let (said, colour) = if some {
        ("What can still be bought is in your cart.", tone::SUCCESS)
    } else {
        ("Nothing of this order can be bought now.", tone::WARNING)
    };
    let mut parts = vec![banner(said, colour)];
    if !found.missing.is_empty() {
        let lines = found.missing.iter().map(|m| text(m, "body"));
        parts.push(card(
            Some("Not as you ordered it"),
            lines.collect::<Vec<_>>(),
        ));
    }
    let (label, route) = if some {
        ("Go to the cart", "cart")
    } else {
        ("Find a product", "products")
    };
    parts.push(button(label, "primary", vec![Action::navigate(route)]));
    Ok(Screen::new("shop-again", "Order again", column(parts)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_left_of_an_order() {
        let mut left = Left::default();
        let now = |wanted: i64, least: i64, most: i64| json!({ "variant": "v", "quantity": wanted, "least": least, "most": most });
        left.take("Cup", &json!({ "variant": "x", "gone": true }));
        left.take("Pot", &now(1, 1, 0));
        left.take("Pan", &now(5, 1, 2));
        left.take("Fork", &now(1, 4, 9));
        assert_eq!(left.lines, [("v".to_owned(), 2), ("v".to_owned(), 4)]);
        let said = [
            "Cup: no longer in the shop.",
            "Pot: sold out.",
            "Pan: only 2 of 5 can be ordered.",
        ];
        assert_eq!(left.missing, said);
    }
}
