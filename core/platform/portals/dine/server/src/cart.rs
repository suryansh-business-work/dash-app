//! What somebody is choosing in an app before it is ordered: a guest for themselves, or one of the team for a table. It
//! is kept here, so that the phone needs to remember nothing, and is forgotten a month after it was last touched.

use crate::kit::{Get, conflict, locked, missing, must, now_ms, random_code};
use crate::menu::{self, Line, Menu, Pick};
use crate::orders::number;
use axum::http::StatusCode;
use mongodb::IndexModel;
use mongodb::bson::{self, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const COLL: &str = "_dine_carts";
const KEPT_MS: i64 = 30 * 86_400_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Chosen {
    pub id: String,
    pub dish: String,
    pub what: String,
    pub options: String,
    pub choices: Vec<String>,
    pub quantity: f64,
    pub note: String,
}

impl From<Line> for Chosen {
    fn from(l: Line) -> Self {
        Self {
            id: random_code(8),
            dish: l.dish,
            what: l.what,
            options: l.options,
            choices: l.picked,
            quantity: l.quantity,
            note: l.note,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Cart {
    pub branch: String,
    /// dine-in, takeaway or delivery.
    pub kind: String,
    /// The table the team takes the order at.
    pub table: String,
    pub lines: Vec<Chosen>,
    /// The restaurant somebody of the team works in.
    pub place: String,
}

impl Cart {
    pub fn count(&self) -> f64 {
        self.lines.iter().map(|l| l.quantity).sum()
    }

    /// Whether the chosen dishes are for another restaurant or table than this.
    pub fn elsewhere(&self, branch: &str, table: &str) -> bool {
        !self.lines.is_empty() && (self.branch != branch || self.table != table)
    }

    pub fn picks(&self) -> Vec<Pick> {
        let one = |l: &Chosen| Pick {
            dish: l.dish.clone(),
            quantity: l.quantity,
            choices: l.choices.clone(),
            note: l.note.clone(),
        };
        self.lines.iter().map(one).collect()
    }
}

/// A dish that is put in the cart.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Put {
    pub branch: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub table: String,
    pub dish: String,
    #[serde(deserialize_with = "number")]
    pub quantity: f64,
    /// Sizes and extras; "" for one that was not taken.
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub note: String,
    /// What was chosen for another restaurant or table may go.
    #[serde(default)]
    pub fresh: bool,
}

pub async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let over = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let index = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(over)
        .build();
    let carts = records.db.collection::<Document>(COLL);
    carts.create_index(index).await.map(|_| ())
}

fn key(org: &str, owner: &str) -> String {
    format!("{org}:{owner}")
}

/// `owner` is `guest:<customer>` or `team:<email>`.
pub async fn load(records: &Records, org: &str, owner: &str) -> ApiResult<Cart> {
    let carts = records.db.collection::<Document>(COLL);
    let mine = carts.find_one(doc! { "_id": key(org, owner) }).await?;
    Ok(mine
        .and_then(|d| bson::from_document(d).ok())
        .unwrap_or_default())
}

async fn save(records: &Records, org: &str, owner: &str, cart: &Cart) -> ApiResult<()> {
    let mut d = bson::to_document(cart).map_err(|e| ApiError::internal(&e))?;
    d.insert("orgId", org);
    d.insert("expireAt", DateTime::from_millis(now_ms() + KEPT_MS));
    let carts = records.db.collection::<Document>(COLL);
    carts
        .replace_one(doc! { "_id": key(org, owner) }, d)
        .upsert(true)
        .await?;
    Ok(())
}

/// Runs `work` on a cart and saves it, one change at a time. A cart whose work fails stays as it was.
pub async fn change<T>(
    records: &Records,
    org: &str,
    owner: &str,
    work: impl AsyncFnOnce(&mut Cart) -> ApiResult<T>,
) -> ApiResult<T> {
    locked(records, org, &format!("cart:{owner}"), async {
        let mut cart = load(records, org, owner).await?;
        let done = work(&mut cart).await?;
        save(records, org, owner, &cart).await?;
        Ok(done)
    })
    .await
}

/// A problem that belongs to no field of the form is said out loud.
pub fn aloud(e: ApiError) -> ApiError {
    if e.status != StatusCode::UNPROCESSABLE_ENTITY {
        return e;
    }
    let fields = e.extra.as_ref().and_then(|(_, f)| f.as_object());
    let silent = ["lines", "kind", "branch", "table", "cashOnDelivery"];
    let said = fields.and_then(|f| silent.iter().find_map(|k| f.get(*k)?.as_str()));
    match said {
        Some(why) => conflict(why),
        None => e,
    }
}

pub async fn put(records: &Records, org: &str, owner: &str, p: Put) -> ApiResult<Cart> {
    let branch = must(records, org, "branches", &p.branch).await?;
    let pick = Pick {
        dish: p.dish,
        quantity: p.quantity,
        choices: p.choices.into_iter().filter(|c| !c.is_empty()).collect(),
        note: p.note,
    };
    let now = menu::now(records, org).await;
    let menu = Menu::load(records, org).await?;
    let priced = menu.price(&branch, &p.kind, &now[11..16], std::slice::from_ref(&pick));
    let line = priced.map_err(aloud)?.remove(0);
    change(records, org, owner, async |cart| {
        if cart.elsewhere(&p.branch, &p.table) {
            if !p.fresh {
                return Err(conflict("You already chose dishes somewhere else."));
            }
            cart.lines.clear();
        }
        cart.branch.clone_from(&p.branch);
        cart.table.clone_from(&p.table);
        cart.kind.clone_from(&p.kind);
        let full = cart.lines.len() >= 100;
        let same = cart
            .lines
            .iter_mut()
            .find(|l| l.dish == line.dish && l.choices == line.picked && l.note == line.note);
        match same {
            Some(l) => l.quantity = (l.quantity + line.quantity).min(500.0),
            None if full => {
                return Err(conflict("An order has up to 100 different dishes."));
            }
            None => cart.lines.push(line.into()),
        }
        Ok(cart.clone())
    })
    .await
}

/// Another quantity of a line; none takes it out.
pub async fn quantity(
    records: &Records,
    org: &str,
    owner: &str,
    line: &str,
    quantity: f64,
) -> ApiResult<Cart> {
    if !(0.0..=500.0).contains(&quantity) || quantity.fract() != 0.0 {
        return Err(conflict("Use 0 to 500."));
    }
    change(records, org, owner, async |cart| {
        let Some(at) = cart.lines.iter().position(|l| l.id == line) else {
            return Err(missing("This dish"));
        };
        if quantity == 0.0 {
            cart.lines.remove(at);
        } else {
            cart.lines[at].quantity = quantity;
        }
        Ok(cart.clone())
    })
    .await
}

/// The dishes of an earlier order, as far as they are still offered.
pub async fn again(
    records: &Records,
    org: &str,
    owner: &str,
    order: &RecordView,
) -> ApiResult<usize> {
    let branch = must(records, org, "branches", order.s("branch")).await?;
    let menu = Menu::load(records, org).await?;
    let now = menu::now(records, org).await;
    let mut lines: Vec<Chosen> = vec![];
    for l in crate::orders::lines(records, org, &order.id).await? {
        let pick = Pick {
            dish: l.s("dish").to_owned(),
            quantity: l.f("quantity"),
            choices: l.list("picked"),
            note: l.s("note").to_owned(),
        };
        let kind = order.s("kind");
        if let Ok(mut fine) = menu.price(&branch, kind, &now[11..16], &[pick]) {
            lines.push(fine.remove(0).into());
        }
    }
    if lines.is_empty() {
        return Err(conflict("None of these dishes is served now."));
    }
    let n = lines.len();
    change(records, org, owner, async |cart| {
        cart.branch.clone_from(&branch.id);
        cart.table.clear();
        order.s("kind").clone_into(&mut cart.kind);
        cart.lines = lines;
        Ok(())
    })
    .await?;
    Ok(n)
}
