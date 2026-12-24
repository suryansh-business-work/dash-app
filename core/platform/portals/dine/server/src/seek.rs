//! Finding a dish or a restaurant by a word, for the food app.

use crate::app::{api, shelf};
use crate::cart::Cart;
use crate::kit::Get;
use crate::menu::{Menu, open_at};
use crate::public::{LOOK, guest};
use crate::screens;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use dashapp_sdui::ui::{column, filter, list, search};
use dashapp_sdui::{Action, Badge, ListItem, Screen, list_page, signal, tone};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

const PAGE: usize = 25;

pub fn page(org: &str) -> Screen {
    let params = json!({ "q": signal("find.q"), "diet": signal("find.diet") });
    let url = format!("{}/find", api(org));
    let diets = [
        ("", "Everything"),
        ("veg", "Veg"),
        ("vegan", "Vegan"),
        ("egg", "Egg"),
        ("meat", "Non-veg"),
    ];
    let found = list(
        "found",
        &url,
        params,
        "Nothing found. Try another word.",
        &[],
    )
    .set(
        "search",
        search("find.q", "A dish, a kitchen or a restaurant"),
    )
    .set("filters", [filter("find.diet", "Food", &diets)]);
    Screen::new("dine-find", "Find", column([found]))
        .state("find.q", "")
        .state("find.diet", "")
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Find {
    q: String,
    diet: String,
    page: usize,
}

pub async fn find(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Find>,
) -> ApiResult<Json<Value>> {
    guest(&st, &h, &org, LOOK).await?;
    let all = found(&st.records, &org, &f).await?;
    let page = f.page.clamp(1, 1000);
    let total = all.len() as u64;
    let rows = all.into_iter().skip((page - 1) * PAGE).take(PAGE).collect();
    Ok(Json(list_page(rows, total, page as u64, PAGE as u64)))
}

fn picture(org: &str, id: &str) -> Option<String> {
    (!id.is_empty()).then(|| format!("/api/public/dine/{org}/photo/{id}"))
}

fn place(org: &str, b: &RecordView, open: bool) -> ListItem {
    let badge = if open {
        Badge::new("Open", tone::SUCCESS)
    } else {
        Badge::new("Closed", tone::NEUTRAL)
    };
    ListItem {
        id: b.id.clone(),
        title: b.s("name").to_owned(),
        image: picture(org, crate::menu::photo(b)),
        subtitle: Some(b.list("cuisines").join(", ")).filter(|s| !s.is_empty()),
        meta: Some(b.s("city").to_owned())
            .filter(|c| !c.is_empty())
            .into_iter()
            .collect(),
        badge: Some(badge),
        on_click: vec![Action::navigate(format!("menu/{}", b.id))],
        ..ListItem::default()
    }
}

/// The restaurants that fit, then the dishes, those of open restaurants first.
async fn found(records: &Records, org: &str, f: &Find) -> ApiResult<Vec<ListItem>> {
    let q = f.q.trim().to_lowercase();
    let fits = |t: &str| t.to_lowercase().contains(&q);
    let now = crate::menu::now(records, org).await;
    let menu = Menu::load(records, org).await?;
    let (mut places, mut open_dishes, mut other) = (vec![], vec![], vec![]);
    for b in screens::branches(records, org).await? {
        let open = open_at(&b, &now);
        let known =
            fits(b.s("name")) || fits(b.s("city")) || b.list("cuisines").iter().any(|c| fits(c));
        if known && !q.is_empty() && f.diet.is_empty() {
            places.push(place(org, &b, open));
        }
        let shelf = shelf(records, org, b, &Cart::default());
        if shelf.kind.is_empty() {
            continue;
        }
        let b = &shelf.branch;
        for c in menu.shown(records, org, b, &shelf.kind, &now[11..16]) {
            for d in c["dishes"].as_array().into_iter().flatten() {
                let said = |k: &str| d[k].as_str().unwrap_or_default();
                let diet = f.diet.is_empty()
                    || said("diet") == f.diet
                    || (f.diet == "veg" && said("diet") == "vegan");
                let named = [
                    said("name"),
                    said("description"),
                    c["name"].as_str().unwrap_or(""),
                ];
                if !diet || !named.into_iter().any(fits) {
                    continue;
                }
                let served = open && d["now"] == true;
                let row = ListItem {
                    id: format!("{}-{}", b.id, said("id")),
                    title: said("name").to_owned(),
                    image: picture(org, said("photo")),
                    subtitle: Some(b.s("name").to_owned()),
                    badge: (!served).then(|| Badge::new("Not now", tone::NEUTRAL)),
                    trailing: Some(money(d["price"].as_f64().unwrap_or(0.0), &shelf.currency)),
                    on_click: vec![Action::navigate(format!("{}/{}", shelf.route, said("id")))],
                    ..ListItem::default()
                };
                if served {
                    open_dishes.push(row);
                } else {
                    other.push(row);
                }
            }
        }
    }
    places.extend(open_dishes);
    places.extend(other);
    Ok(places)
}
