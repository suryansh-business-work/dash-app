//! Sitting at a table with the food app: the guest photographs the table's QR code or types it, orders from the menu of
//! the restaurant, sees what the table has and calls the team. A phone's own camera opens the page of the web instead.

use crate::app::{api, owner};
use crate::cart;
use crate::floor;
use crate::kit::{Get, conflict, find, invalid};
use crate::menu::open_at;
use crate::orders;
use crate::public::{WRITE, app as system, guest};
use crate::screens::{self, Shelf, go, line, many, opens, wrapped};
use axum::extract::{Multipart, Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, capture, card, column, section, submit, text, text_field, timeline,
};
use dashapp_sdui::{Action, Condition, Screen, signal, tone};
use image::{ImageReader, Limits, imageops::FilterType};
use portal_engine::customer::Customer;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Cursor;

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;

/// Seconds between two looks at what the table has.
const LOOKS: u32 = 20;
/// Neither side of a photo is longer; a phone sends far less.
const LONGEST: u32 = 9000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/dine/{org}/me/table", post(sit))
        .route("/public/dine/{org}/me/table/{code}/call", post(ask))
}

/// The photo of a QR code is larger than other requests.
pub fn uploads() -> Router<AppState> {
    Router::new().route("/public/dine/{org}/me/table-photo", post(photo))
}

/// The code in what somebody typed, or in the address a QR code opens (`…/t/{org}/{code}`).
fn code_in(typed: &str) -> &str {
    let path = typed.trim().split(['?', '#']).next().unwrap_or_default();
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Sit {
    code: String,
    /// What the photo was read as ([`photo`]).
    photo: Value,
}

async fn sit(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(s): Json<Sit>) -> Answer {
    guest(&st, &h, &org, WRITE).await?;
    let code = s.photo["id"].as_str().unwrap_or_else(|| code_in(&s.code));
    let t = floor::by_code(&st.records, &org, code).await;
    let t = t.map_err(|_| invalid("code", "No table has this code. Look at it again."))?;
    Ok(Json(json!({ "route": format!("table/{}", t.s("code")) })))
}

/// What the QR codes in a picture say.
fn read(bytes: Vec<u8>) -> Option<Vec<String>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LONGEST);
    limits.max_image_height = Some(LONGEST);
    reader.limits(limits);
    let photo = reader.decode().ok()?;
    // A code that fills a photo is read better, and much faster, when it is not too large.
    let mut all = vec![];
    for side in [900, 1800] {
        let grey = if photo.width().max(photo.height()) > side {
            photo.resize(side, side, FilterType::Triangle).into_luma8()
        } else {
            photo.to_luma8()
        };
        let (w, h) = (grey.width() as usize, grey.height() as usize);
        let at = |x: usize, y: usize| grey.as_raw()[y * w + x];
        let mut ready = rqrr::PreparedImage::prepare_from_greyscale(w, h, at);
        let grids = ready.detect_grids();
        all.extend(
            grids
                .iter()
                .filter_map(|g| g.decode().ok())
                .map(|(_, said)| said),
        );
        if !all.is_empty() {
            break;
        }
    }
    Some(all)
}

/// Reads the QR code in a photo; nothing of the photo is kept.
async fn photo(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    mut parts: Multipart,
) -> Answer {
    guest(&st, &h, &org, WRITE).await?;
    let bad = |e: axum::extract::multipart::MultipartError| ApiError::bad_request(e.body_text());
    let mut bytes = vec![];
    while let Some(part) = parts.next_field().await.map_err(bad)? {
        if part.name() == Some("file") {
            bytes = part.bytes().await.map_err(bad)?.to_vec();
        }
    }
    let read = tokio::task::spawn_blocking(move || read(bytes)).await;
    let said = read.map_err(|e| ApiError::internal(&e))?;
    let said = said.ok_or_else(|| conflict("This is no photo. Take another one."))?;
    for one in &said {
        if let Ok(t) = floor::by_code(&st.records, &org, code_in(one)).await {
            return Ok(Json(json!({ "id": t.s("code"), "name": t.s("name") })));
        }
    }
    Err(conflict(if said.is_empty() {
        "No QR code can be seen. Hold the phone closer and take another photo."
    } else {
        "This is not the code of a table here."
    }))
}

#[derive(Deserialize)]
struct Ask {
    what: String,
}

async fn ask(
    State(st): St,
    h: HeaderMap,
    Path((org, code)): Path<(String, String)>,
    Json(a): Json<Ask>,
) -> Answer {
    guest(&st, &h, &org, WRITE).await?;
    let t = floor::by_code(&st.records, &org, &code).await?;
    let after = floor::call(&st.records, &org, &t.id, &a.what, &system()).await?;
    Ok(Json(json!({ "call": after.s("call") })))
}

/// Where a guest says which table they sit at.
pub fn find_table(org: &str) -> Screen {
    let base = api(org);
    let sit = |body: Value| {
        let then = vec![Action::navigate("$event.route")];
        Action::send("POST", format!("{base}/table"), body, "table", then)
    };
    let scan = card(
        Some("Photograph the code"),
        [
            text("Take a photo of the QR code on your table.", "body"),
            capture(
                "photo",
                "table.photo",
                "Take the photo",
                &format!("{base}/table-photo"),
                "table.errors",
                "photo",
            ),
            submit(
                "Go to my table",
                "table.busy",
                Some(Condition::not_empty("table.photo")),
                vec![sit(json!({ "photo": signal("table.photo") }))],
            ),
        ],
    );
    let write = card(
        Some("Or write it"),
        [
            text_field(
                "table.code",
                "Code or link of the table",
                "table.errors",
                "code",
            ),
            submit(
                "Open",
                "table.busy",
                Some(Condition::not_empty("table.code")),
                vec![sit(json!({ "code": signal("table.code") }))],
            ),
        ],
    );
    Screen::new("dine-find-table", "Your table", column([scan, write]))
        .form("table", &[("photo", Value::Null), ("code", json!(""))])
}

/// The table as [`Shelf`] and cart know it: by its code, which stops working when the restaurant renews it.
pub async fn shelf(records: &Records, org: &str, code: &str) -> ApiResult<Shelf> {
    let t = floor::by_code(records, org, code).await?;
    Ok(Shelf {
        api: api(org),
        kind: "dine-in".into(),
        table: code.to_owned(),
        route: format!("table/{code}"),
        currency: records.currency(org),
        org: org.to_owned(),
        photos: true,
        branch: floor::branch(records, org, &t).await?,
    })
}

/// The table: what it has, the team at a tap, and the menu.
pub async fn table(records: &Records, org: &str, code: &str, c: &Customer) -> ApiResult<Screen> {
    let t = floor::by_code(records, org, code).await?;
    let shelf = shelf(records, org, code).await?;
    let cart = cart::load(records, org, &owner(c)).await?;
    let now = crate::menu::now(records, org).await;
    let open = open_at(&shelf.branch, &now);
    let mut head = vec![line(
        t.s("name"),
        "title",
        vec![text(shelf.branch.s("name"), "caption")],
    )];
    if !open {
        head.push(banner("The restaurant is closed now.", tone::WARNING));
    }
    if !cart.lines.is_empty() && cart.table == code {
        let n = many(cart.count(), "dish", "dishes");
        head.push(go(&format!("Your order: {n}"), "primary", "cart"));
    }
    let live = json!({ "table": t.id, "status": { "$in": orders::LIVE } });
    let live = find(records, org, "orders", live).await?;
    if !live.is_empty() {
        let rows = live.iter().map(|o| {
            let word = screens::status_word(o.s("status"));
            let title = format!("{word} · {}", money(o.f("total"), &shelf.currency));
            let items = o.s("items").replace('\n', ", ");
            let tone = screens::status_tone(o.s("status"));
            if o.s("customer") == c.id {
                opens(&title, &items, tone, format!("order/{}", o.id))
            } else {
                json!({ "title": title, "subtitle": items, "tone": tone })
            }
        });
        let due = live.iter().map(|o| o.f("due")).sum();
        let due = format!("Still to pay: {}", money(due, &shelf.currency));
        head.push(section(
            "On this table",
            [timeline(rows.collect::<Vec<_>>()), text(due, "body")],
        ));
    }
    let call = |label: &str, what: &str| {
        let url = format!("{}/table/{code}/call", shelf.api);
        let then = vec![
            Action::toast("The team is told", tone::SUCCESS),
            Action::Reload,
        ];
        let ask = Action::send("POST", url, json!({ "what": what }), "call", then);
        button(label, "secondary", vec![ask]).set("busy", "call.busy")
    };
    head.push(match t.s("call") {
        "" => wrapped([
            call("Call the waiter", "waiter"),
            call("Water, please", "water"),
            call("The bill, please", "bill"),
        ]),
        _ => badge("Somebody comes to you", tone::INFO),
    });
    let all = screens::categories(records, org, &shelf.branch, "dine-in").await?;
    let screen = Screen::new(&format!("dine-table-{}", t.id), t.s("name"), column([])).every(LOOKS);
    Ok(screens::menu(screen, head, &all, &shelf, &cart, open).form("call", &[]))
}

#[cfg(test)]
mod tests {
    use super::code_in;

    #[test]
    fn a_code_is_found_in_its_address() {
        for typed in [
            "abc",
            " abc ",
            "https://dine.test/t/acme/abc",
            "https://dine.test/t/acme/abc/?from=qr#menu",
        ] {
            assert_eq!(code_in(typed), "abc", "{typed}");
        }
        assert_eq!(code_in(""), "");
    }
}
