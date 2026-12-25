//! The shop's MCP tools, next to the engine's generic record tools. They call the same functions as the routes, so the
//! same rules hold. Amounts are in the organization's currency, with at most two decimals.

mod back;
mod gift;
mod online;
mod page;
mod vendors;

use crate::orders::steps::{self, Cancel, Pay, Refund, Step};
use crate::own::Find;
use crate::parcels::packs::first;
use crate::parcels::{self, Act, Book, Measure, Tell, desk};
use crate::routes::{change_settings, full_product};
use crate::settings::{Patch, Settings};
use crate::stock::{self, LevelQuery};
use crate::util::managers_only;
use crate::{
    activity, ai, alerts, bulk, carts, collections, coupons, credit, customers, dashboard,
    giftcards, orders, postcodes, products, referrals, remittances, returns, reviews,
    subscriptions, tx, warehouses,
};
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Id {
    /// The record's id.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OrderKey {
    /// The order's record id or number (ORD-1001).
    order: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ParcelKey {
    /// The order's record id or number (ORD-1001).
    order: String,
    /// Which parcel of the order, for one that goes out in several (`n` of `otherParcels`); the first when left out.
    #[serde(default = "first")]
    n: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ParcelPrices {
    /// The order's record id or number (ORD-1001).
    order: String,
    /// Which parcel of the order, for one that goes out in several (`n` of `otherParcels`); the first when left out.
    #[serde(default = "first")]
    n: usize,
    #[serde(default)]
    parcel: Measure,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ParcelBook {
    /// The order's record id or number (ORD-1001).
    order: String,
    /// Which parcel of the order, for one that goes out in several (`n` of `otherParcels`); the first when left out.
    #[serde(default = "first")]
    n: usize,
    #[serde(default)]
    book: Book,
}

/// What the shop answers about a parcel that needs somebody.
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Answer {
    /// Try to deliver it again.
    Retry,
    /// Bring it back to the shop.
    Return,
    /// Nothing more to do: take it off the list.
    Done,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ParcelAnswer {
    /// The order's record id or number (ORD-1001).
    order: String,
    /// Which parcel of the order, for one that goes out in several (`n` of `otherParcels`); the first when left out.
    #[serde(default = "first")]
    n: usize,
    answer: Answer,
    #[serde(default)]
    tell: Tell,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CouponRules {
    /// The coupon's record id.
    id: String,
    rules: coupons::RulesInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveProduct {
    /// The product's record id; leave it out to create one.
    id: Option<String>,
    product: products::Input,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CardPaid {
    /// The gift card's id.
    id: String,
    payment: giftcards::Paid,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CardAgain {
    /// The gift card's id.
    id: String,
    /// Another email address to send it to; left out, the one it has.
    #[serde(default)]
    email: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SubscriptionChange {
    /// The subscription's id.
    id: String,
    change: subscriptions::Change,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CardStop {
    /// The gift card's id.
    id: String,
    cancel: giftcards::Stop,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SavePostcodes {
    /// 1 to 1,000 postal codes to add or change.
    list: Vec<postcodes::Input>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Codes {
    /// 1 to 1,000 postal codes.
    codes: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostcodeFile {
    /// A CSV text with the column Postal code and any of Area, City, State, Days, Pay on delivery, Active.
    csv: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProductStatus {
    /// 1 to 100 product record ids.
    ids: Vec<String>,
    /// draft, active (on sale) or archived.
    status: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveCollection {
    /// The collection's record id; leave it out to create one.
    id: Option<String>,
    collection: collections::Input,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveWarehouse {
    /// The warehouse's id; leave it out to add one.
    id: Option<String>,
    warehouse: warehouses::Input,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ParcelFile {
    /// A CSV text with the column SKU and any of Weight (g), Length (cm), Width (cm), Height (cm).
    csv: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SendAlerts {
    /// Only those who wait for this product (a record id).
    product: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Describe {
    /// The product's record id.
    id: String,
    /// Facts about the product and what the texts should be like.
    #[serde(default)]
    notes: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangeOrder {
    /// The order's record id or number.
    order: String,
    /// The whole order as it should be, with every line.
    change: orders::Input,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OrderContact {
    /// The order's record id or number.
    order: String,
    change: orders::Contact,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OrderStep {
    /// The order's record id or number.
    order: String,
    step: Step,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OrderPay {
    /// The order's record id or number.
    order: String,
    payment: Pay,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OrderRefund {
    /// The order's record id or number.
    order: String,
    refund: Refund,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OrderCancel {
    /// The order's record id or number.
    order: String,
    cancel: Cancel,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OrderNote {
    /// The order's record id or number.
    order: String,
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReturnStep {
    /// The return's record id.
    id: String,
    step: returns::Step,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReturnRefund {
    /// The return's record id.
    id: String,
    refund: Refund,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveCustomer {
    /// The customer's record id; leave it out to create one.
    id: Option<String>,
    customer: customers::Input,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ModerateReview {
    /// The review's record id.
    id: String,
    change: reviews::Moderate,
}

/// The id of an order named by id or number.
async fn order_id(call: &ToolCall, key: &str) -> ApiResult<String> {
    Ok(orders::find(&call.state.records, &call.org, key)
        .await?
        .id()
        .to_owned())
}

async fn order_view(call: &ToolCall, o: &tx::Stored) -> ApiResult<Value> {
    orders::view(&call.state.records, &call.org, o).await
}

async fn return_view(call: &ToolCall, r: &tx::Stored) -> ApiResult<Value> {
    returns::view(&call.state.records, &call.org, r).await
}

/// What the shop's staff (plain members) may use, as in the portal; the other tools are for owners and admins.
const STAFF: [&str; 61] = [
    "list_subscriptions",
    "get_subscription",
    "change_subscription",
    "get_coupon",
    "get_product_activity",
    "list_parcels_needing_action",
    "answer_parcel_problem",
    "book_parcels",
    "get_parcel_labels",
    "list_cod_orders",
    "list_cod_payouts",
    "record_cod_payout",
    "ask_parcel_prices",
    "book_parcel",
    "get_parcel_label",
    "track_parcel",
    "cancel_parcel",
    "change_products",
    "import_parcels",
    "get_collection",
    "preview_collection",
    "save_collection",
    "delete_collection",
    "send_stock_alerts",
    "get_shop_dashboard",
    "get_product",
    "save_product",
    "set_product_status",
    "duplicate_product",
    "suggest_product_texts",
    "list_stock",
    "adjust_stock",
    "get_shop_settings",
    "quote_order",
    "place_order",
    "get_order",
    "change_order",
    "change_order_contact",
    "record_payment",
    "set_order_status",
    "add_order_note",
    "cancel_order",
    "open_return",
    "get_return",
    "set_return_status",
    "get_customer",
    "save_customer",
    "get_loyalty_overview",
    "add_review",
    "moderate_review",
    "list_store_credit",
    "list_gift_cards",
    "get_gift_card",
    "list_gift_card_orders",
    "get_gift_card_order",
    "record_gift_card_payment",
    "get_referral_report",
    "list_carts",
    "send_cart_reminder",
    "list_delivery_postcodes",
    "list_warehouses",
];

/// The operator, or an owner or admin of the organization.
fn manages(call: &ToolCall) -> bool {
    call.person.as_ref().is_none_or(|p| p.manages())
}

pub fn tools() -> Vec<McpTool> {
    let mut all = catalogue();
    all.extend(shelf_tools());
    all.extend(order_tools());
    all.extend(parcel_tools());
    all.extend(back::tools());
    all.extend(gift::tools());
    all.extend(page::tools());
    all.extend(online::tools());
    all.extend(desk_tools());
    all.extend(people_tools());
    all.extend(program_tools());
    all.extend(postcode_tools());
    all.extend(warehouse_tools());
    all.extend(vendors::tools());
    all.into_iter()
        .map(|t| {
            let name = t.name.as_str();
            let staff = STAFF
                .iter()
                .chain(&back::STAFF)
                .chain(&gift::STAFF)
                .chain(&page::STAFF);
            let staff = staff.chain(&online::STAFF).chain(&vendors::STAFF);
            if { staff }.any(|s| *s == name) {
                t.for_members()
            } else {
                t
            }
        })
        .collect()
}

fn warehouse_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_warehouses",
            "Where products lie and couriers fetch parcels, the main one first. An order with products of two warehouses goes out in two parcels. `courier` says whether the courier knows the address: ready, waiting (it checks), failed, or empty when nobody asked.",
            |c: ToolCall, _: Nothing| async move {
                warehouses::list(&c.state.records, &c.org).await
            },
        ),
        McpTool::write(
            "save_warehouse",
            "Adds or changes a warehouse. The main one holds every product that names none; making another one the main one takes it from the old one. Put products there with change_products.",
            |c: ToolCall, a: SaveWarehouse| async move {
                let id = a.id.as_deref();
                warehouses::save(&c.state.records, &c.org, id, &a.warehouse, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "delete_warehouse",
            "Deletes a warehouse nothing lies in and nothing is sent from.",
            |c: ToolCall, a: Id| async move {
                warehouses::delete(&c.state.records, &c.org, &a.id, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "register_warehouse",
            "Tells the courier about a warehouse's address, or asks how far that is. The answer comes a moment later: list the warehouses again.",
            |c: ToolCall, a: Id| async move {
                warehouses::register(&c.state.records, &c.org, &a.id, &c.actor).await
            },
        )
        .confirmed(),
    ]
}

fn shelf_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "change_products",
            "Files up to 100 products under a category or brand, puts them into a warehouse, or sets the parcel (grams, centimetres) of all their variants. Answers what became of each.",
            |c: ToolCall, a: bulk::Set| async move {
                bulk::set(&c.state.records, &c.org, &a, &c.actor).await
            },
        ),
        McpTool::write(
            "import_parcels",
            "Sets the weight and size of variants by SKU from a CSV text. Blank cells stay as they are; rows with a problem are answered and left out.",
            |c: ToolCall, a: ParcelFile| async move {
                bulk::import(&c.state.records, &c.org, &a.csv, &c.actor).await
            },
        ),
        McpTool::read(
            "get_collection",
            "A collection of the shop page with its products. Find collections with list_records of the module collections.",
            |c: ToolCall, a: Id| async move {
                let missing = collections::MISSING;
                let r = &c.state.records;
                let found = tx::read(r, &c.org, collections::MODULE, &a.id, missing).await?;
                collections::view(r, &c.org, &found).await
            },
        ),
        McpTool::read(
            "preview_collection",
            "Which products the rules of a collection would find: the first twelve and how many. Nothing is saved.",
            |c: ToolCall, a: collections::Input| async move {
                collections::preview(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::write(
            "save_collection",
            "Creates or changes a collection of the shop page: products chosen by hand, or found by rules such as a category, a brand, tags, a price range or at least so much off.",
            |c: ToolCall, a: SaveCollection| async move {
                let r = &c.state.records;
                let id = a.id.as_deref();
                let saved = collections::save(r, &c.org, id, &a.collection, &c.actor).await?;
                collections::view(r, &c.org, &saved).await
            },
        ),
        McpTool::write(
            "delete_collection",
            "Deletes a collection. Its products stay.",
            |c: ToolCall, a: Id| async move {
                collections::delete(&c.state.records, &c.org, &a.id, &c.actor).await?;
                Ok(json!({ "ok": true }))
            },
        )
        .confirmed(),
        McpTool::write(
            "send_stock_alerts",
            "Emails the shoppers who wait for something that can be bought again. This also happens by itself every 15 minutes.",
            |c: ToolCall, a: SendAlerts| async move {
                let only = a.product.as_deref();
                let sent = alerts::send(&c.state.records, &c.org, only, &c.actor).await?;
                Ok(json!({ "sent": sent }))
            },
        )
        .confirmed(),
    ]
}

fn catalogue() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_shop_dashboard",
            "Sales, orders, units, average order, top products, low stock and what waits to be done, for the last 7, 30, 90 or 365 days.",
            |c: ToolCall, q: dashboard::Query| async move {
                dashboard::dashboard(&c.state.records, &c.org, &q).await
            },
        ),
        McpTool::read(
            "get_product",
            "A product with its options, variants (price, SKU, stock), page texts, what it still needs to go on sale and its sales of the last 30 days.",
            |c: ToolCall, a: Id| async move {
                full_product(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::read(
            "get_product_activity",
            "The last 30 days of a product, day by day (page openings, pieces sold, sales, stock in and out), and its latest changes with who made them.",
            |c: ToolCall, a: Id| async move {
                activity::of(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::write(
            "save_product",
            "Creates or changes a product with its variants. Read it first with get_product and send its version. A list of variants replaces the one there is.",
            |c: ToolCall, a: SaveProduct| async move {
                let r = &c.state.records;
                let p = products::save(r, &c.org, a.id.as_deref(), &a.product, &c.actor).await?;
                products::view(r, &c.org, &p).await
            },
        ),
        McpTool::write(
            "set_product_status",
            "Puts products on sale (active), back to draft or away (archived), up to 100 at once. Answers what became of each; a product that is not ready says what it needs.",
            |c: ToolCall, a: ProductStatus| async move {
                products::set_status(&c.state.records, &c.org, &a.ids, &a.status, &c.actor).await
            },
        ),
        McpTool::write(
            "duplicate_product",
            "Makes a draft copy of a product, with new SKUs and no stock.",
            |c: ToolCall, a: Id| async move {
                let r = &c.state.records;
                let p = products::duplicate(r, &c.org, &a.id, &c.actor).await?;
                products::view(r, &c.org, &p).await
            },
        ),
        McpTool::write(
            "delete_product",
            "Deletes a product. Refused while orders with it are still to be sent; archiving is usually better.",
            |c: ToolCall, a: Id| async move {
                products::delete(&c.state.records, &c.org, &a.id, &c.actor).await?;
                Ok(json!({ "ok": true }))
            },
        )
        .confirmed(),
        McpTool::read(
            "suggest_product_texts",
            "The AI writes a product's description, highlights, specifications, questions and search texts. Nothing is saved: show them, then use save_product.",
            |c: ToolCall, a: Describe| async move {
                ai::describe(&c.state.records, &c.org, &a.id, &a.notes, &c.actor.email).await
            },
        ),
        McpTool::read(
            "list_stock",
            "What is left of every variant, the emptiest first; only = low or out narrows it down. Finds variants by name, SKU or barcode, with the ids orders need.",
            |c: ToolCall, q: LevelQuery| async move {
                stock::levels(&c.state.records, &c.org, &q).await
            },
        ),
        McpTool::write(
            "adjust_stock",
            "Changes stock by hand: pieces that came in or left, or a count of the shelf. Saved for all lines or none, and written in the stock log.",
            |c: ToolCall, a: stock::Adjust| async move {
                stock::adjust(&c.state.records, &c.org, &a, &c.actor).await
            },
        ),
        McpTool::read(
            "get_shop_settings",
            "How the shop works: its details, number prefixes, tax in prices, shipping tax, rounding, low-stock level, return days, what products need to go on sale, loyalty points, and the shop page with how shoppers pay and which emails they get.",
            |c: ToolCall, _: Nothing| async move {
                Ok(Settings::of(&c.state.records, &c.org).await?.json())
            },
        ),
        McpTool::write(
            "save_shop_settings",
            "Changes how the shop works. Only what is given changes. Orders already placed keep their prices.",
            |c: ToolCall, p: Patch| async move {
                change_settings(&c.state.records, &c.org, p, &c.actor).await
            },
        )
        .confirmed(),
    ]
}

fn order_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "quote_order",
            "Works out what an order would cost (discount, shipping, tax, points), which shipping rates fit and whether everything is in stock. Nothing is saved.",
            |c: ToolCall, i: orders::Input| async move {
                orders::quote(&c.state.records, &c.org, &i, None).await
            },
        ),
        McpTool::write(
            "place_order",
            "Places an order: takes the stock, works out the money and adds the customer when they are new. Quote it first. Give `reference` when the order comes from another system, so that it cannot be placed twice.",
            |c: ToolCall, i: orders::Input| async move {
                let o = orders::place(&c.state.records, &c.org, &i, &c.actor).await?;
                order_view(&c, &o).await
            },
        ),
        McpTool::read(
            "get_order",
            "An order with its lines, money, addresses, payments, returns, timeline and what can be done with it now.",
            |c: ToolCall, a: OrderKey| async move {
                let o = orders::find(&c.state.records, &c.org, &a.order).await?;
                order_view(&c, &o).await
            },
        ),
        McpTool::write(
            "change_order",
            "Changes what was ordered, for an order that waits for its payment. Send the whole order as it should be; products already in it keep their price unless you give one.",
            |c: ToolCall, a: ChangeOrder| async move {
                let id = order_id(&c, &a.order).await?;
                let o = orders::change(&c.state.records, &c.org, &id, &a.change, &c.actor).await?;
                order_view(&c, &o).await
            },
        ),
        McpTool::write(
            "change_order_contact",
            "Changes the name, contact or address of an order that was not sent yet.",
            |c: ToolCall, a: OrderContact| async move {
                let id = order_id(&c, &a.order).await?;
                let o = orders::contact(&c.state.records, &c.org, &id, &a.change, &c.actor).await?;
                order_view(&c, &o).await
            },
        ),
        McpTool::write(
            "record_payment",
            "Records money received for an order; without an amount, everything that is due. It does not charge anyone.",
            |c: ToolCall, a: OrderPay| async move {
                let id = order_id(&c, &a.order).await?;
                let o = steps::pay(&c.state.records, &c.org, &id, &a.payment, &c.actor).await?;
                order_view(&c, &o).await
            },
        ),
        McpTool::write(
            "set_order_status",
            "Moves an order on: packed, shipped (with courier and tracking) or delivered. Only forward. Unpaid orders move only when they are paid on delivery.",
            |c: ToolCall, a: OrderStep| async move {
                let id = order_id(&c, &a.order).await?;
                let o = steps::step(&c.state.records, &c.org, &id, &a.step, &c.actor).await?;
                order_view(&c, &o).await
            },
        ),
        McpTool::write(
            "add_order_note",
            "Writes a note on an order's timeline.",
            |c: ToolCall, a: OrderNote| async move {
                let id = order_id(&c, &a.order).await?;
                let o = orders::note(&c.state.records, &c.org, &id, &a.note, &c.actor).await?;
                order_view(&c, &o).await
            },
        ),
        McpTool::write(
            "refund_order",
            "Gives money back for an order, at most what was paid. With the method `original` the payment gateway sends it to the card or account an online payment came from; with any other method this only writes down what somebody already gave back.",
            |c: ToolCall, a: OrderRefund| async move {
                let id = order_id(&c, &a.order).await?;
                let o = steps::refund(&c.state.records, &c.org, &id, &a.refund, &c.actor).await?;
                order_view(&c, &o).await
            },
        )
        .confirmed(),
        McpTool::write(
            "cancel_order",
            "Cancels an order that was not sent yet: stock and points go back, and the payment too when a refund is given (method `original`: through the payment gateway) or the shop settings say that online payments go back by themselves.",
            |c: ToolCall, a: OrderCancel| async move {
                if a.cancel.refund.is_some() && !manages(&c) {
                    return Err(managers_only("give money back"));
                }
                let id = order_id(&c, &a.order).await?;
                let o = steps::cancel(&c.state.records, &c.org, &id, &a.cancel, &c.actor).await?;
                order_view(&c, &o).await
            },
        )
        .confirmed(),
        McpTool::write(
            "open_return",
            "Opens a return for pieces of a delivered order.",
            |c: ToolCall, i: returns::Input| async move {
                let r =
                    returns::open(&c.state.records, &c.org, &i, manages(&c), &c.actor).await?;
                return_view(&c, &r).await
            },
        ),
        McpTool::read(
            "get_return",
            "A return with its products, what they are worth, its timeline and what can be done with it now.",
            |c: ToolCall, a: Id| async move {
                let r = tx::read(&c.state.records, &c.org, returns::MODULE, &a.id, returns::MISSING)
                    .await?;
                return_view(&c, &r).await
            },
        ),
        McpTool::write(
            "set_return_status",
            "Approves, rejects, receives (and puts pieces back in stock) or closes a return.",
            |c: ToolCall, a: ReturnStep| async move {
                let r = returns::step(&c.state.records, &c.org, &a.id, &a.step, &c.actor).await?;
                return_view(&c, &r).await
            },
        ),
        McpTool::write(
            "refund_return",
            "Gives the money of a received return back; without an amount, what its pieces cost the customer. The method `original` sends it through the payment gateway, any other one writes down what was already given back.",
            |c: ToolCall, a: ReturnRefund| async move {
                let r =
                    returns::refund(&c.state.records, &c.org, &a.id, &a.refund, &c.actor).await?;
                return_view(&c, &r).await
            },
        )
        .confirmed(),
    ]
}

async fn parcel_act(c: ToolCall, a: ParcelKey, what: Act) -> ApiResult<Value> {
    let id = order_id(&c, &a.order).await?;
    let o = parcels::act(
        &c.state.records,
        &c.org,
        (&id, a.n),
        what,
        &Tell::default(),
        &c.actor,
    )
    .await?;
    order_view(&c, &o).await
}

/// The shipping desk: parcels that need somebody, many orders at once, and money collected at the door.
fn desk_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_parcels_needing_action",
            "Parcels that wait for somebody at the shop, the oldest first, with how many there are of each. `status` is booking (the courier could not be booked), pickup (booked two days ago and not fetched), delivery (could not be delivered) or back (comes back, came back or is lost).",
            |c: ToolCall, a: Find| async move { desk::needs(&c.state.records, &c.org, &a).await },
        ),
        McpTool::write(
            "answer_parcel_problem",
            "Answers a parcel that could not be delivered: retry (with a note and a day for the courier) or return to the shop. done takes any parcel off the list of those that need somebody.",
            |c: ToolCall, a: ParcelAnswer| async move {
                let r = &c.state.records;
                let id = order_id(&c, &a.order).await?;
                let o = match a.answer {
                    Answer::Retry => {
                        parcels::act(r, &c.org, (&id, a.n), Act::Retry, &a.tell, &c.actor).await?
                    }
                    Answer::Return => {
                        parcels::act(r, &c.org, (&id, a.n), Act::Return, &a.tell, &c.actor).await?
                    }
                    Answer::Done => parcels::settle(r, &c.org, (&id, a.n), &a.tell, &c.actor).await?,
                };
                order_view(&c, &o).await
            },
        )
        .confirmed(),
        McpTool::write(
            "book_parcels",
            "Books the recommended courier for 1 to 50 orders (record ids), which costs money; also again for those whose booking failed. Answers what became of each; the couriers answer a moment later.",
            |c: ToolCall, a: desk::Many| async move {
                desk::send_out(&c.state.records, &c.org, &a, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "get_parcel_labels",
            "The couriers' labels of 1 to 100 orders (record ids) as links. Where there is none yet it is asked for: call again a moment later.",
            |c: ToolCall, a: desk::Many| async move {
                desk::labels(&c.state.records, &c.org, &a, &c.actor).await
            },
        ),
        McpTool::read(
            "list_cod_orders",
            "Money collected at the door: orders paid on delivery that were sent in the last 7, 30, 90 or 365 days, with what is on the way, with the couriers and received. `status` is on-the-way, with-courier or received.",
            |c: ToolCall, a: remittances::Query| async move {
                remittances::ledger(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::read(
            "list_cod_payouts",
            "What couriers passed on of the money they collected, newest first, with the orders of each payout and what the courier kept.",
            |c: ToolCall, a: Find| async move {
                remittances::list(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::write(
            "record_cod_payout",
            "Records that a courier passed on the money of 1 to 100 delivered orders: each of them is paid then. It does not move money.",
            |c: ToolCall, a: remittances::Input| async move {
                remittances::record(&c.state.records, &c.org, &a, &c.actor).await
            },
        )
        .confirmed(),
    ]
}

fn parcel_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "ask_parcel_prices",
            "Asks the couriers what they want for an order's parcel. Nothing is booked. Weight (grams) and size (centimetres) come from the products and the settings unless you give them. The answer comes a moment later: read the order until `parcel.waiting` is null, then `parcel.prices` has the couriers. An order with products of several warehouses goes out in several parcels: `otherParcels` has the second and later ones.",
            |c: ToolCall, a: ParcelPrices| async move {
                let id = order_id(&c, &a.order).await?;
                let o = parcels::rates(&c.state.records, &c.org, &id, a.n, &a.parcel, &c.actor).await?;
                order_view(&c, &o).await
            },
        ),
        McpTool::write(
            "book_parcel",
            "Books a courier for an order, which costs money: tell the person the courier and the price first. Ask for the prices before. Works once; the order becomes packed when the courier answers (`parcel.status` is booked).",
            |c: ToolCall, a: ParcelBook| async move {
                let id = order_id(&c, &a.order).await?;
                let o = parcels::book(&c.state.records, &c.org, &id, a.n, &a.book, &c.actor).await?;
                order_view(&c, &o).await
            },
        )
        .confirmed(),
        McpTool::write(
            "get_parcel_label",
            "Asks the courier for the label of a booked parcel; `parcel.labelUrl` has it a moment later.",
            |c: ToolCall, a: ParcelKey| parcel_act(c, a, Act::Label),
        ),
        McpTool::write(
            "track_parcel",
            "Asks the courier where a parcel is now; `parcel.status` and `parcel.steps` have it a moment later. It is also asked by itself every few hours.",
            |c: ToolCall, a: ParcelKey| parcel_act(c, a, Act::Track),
        ),
        McpTool::write(
            "cancel_parcel",
            "Calls a booked parcel back before the courier fetched it. The order stays and can be booked again.",
            |c: ToolCall, a: ParcelKey| parcel_act(c, a, Act::Cancel),
        )
        .confirmed(),
    ]
}

fn people_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_customer",
            "A customer of the shop with their orders, returns, reviews and points.",
            |c: ToolCall, a: Id| async move { customers::view(&c.state.records, &c.org, &a.id).await },
        ),
        McpTool::write(
            "save_customer",
            "Creates or changes a customer. Two customers cannot have the same email.",
            |c: ToolCall, a: SaveCustomer| async move {
                let s = customers::save(
                    &c.state.records,
                    &c.org,
                    a.id.as_deref(),
                    &a.customer,
                    &c.actor,
                )
                .await?;
                Ok(s.view)
            },
        ),
        McpTool::write(
            "delete_customer",
            "Deletes a customer who never ordered.",
            |c: ToolCall, a: Id| async move {
                customers::delete(&c.state.records, &c.org, &a.id, &c.actor).await?;
                Ok(json!({ "ok": true }))
            },
        )
        .confirmed(),
        McpTool::read(
            "get_loyalty_overview",
            "The points program: members, points outstanding and their worth, what moved in 30 days and who has the most.",
            |c: ToolCall, _: Nothing| async move { customers::loyalty(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "adjust_points",
            "Gives a customer points, or takes them with a minus.",
            |c: ToolCall, a: customers::Adjust| async move {
                customers::adjust(&c.state.records, &c.org, &a, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "add_review",
            "Adds a customer's review of a product. It waits to be checked unless `show` is true.",
            |c: ToolCall, a: reviews::Input| async move {
                Ok(reviews::add(&c.state.records, &c.org, &a, &c.actor)
                    .await?
                    .view)
            },
        ),
        McpTool::write(
            "moderate_review",
            "Shows (published) or hides a review, and writes the shop's reply.",
            |c: ToolCall, a: ModerateReview| async move {
                let r =
                    reviews::moderate(&c.state.records, &c.org, &a.id, &a.change, &c.actor).await?;
                Ok(r.view)
            },
        ),
        McpTool::write(
            "delete_review",
            "Deletes a review. Hiding it is usually better.",
            |c: ToolCall, a: Id| async move {
                reviews::delete(&c.state.records, &c.org, &a.id, &c.actor).await?;
                Ok(json!({ "ok": true }))
            },
        )
        .confirmed(),
    ]
}

/// Store credit, gift cards, friends and carts.
fn program_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_store_credit",
            "The log of store credit, newest first, with what customers have in all. `status` is a kind: given, taken, refund, gift-card, referral, used, given-back or expired.",
            |c: ToolCall, a: Find| async move {
                credit::list(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::write(
            "adjust_store_credit",
            "Gives a customer store credit, or takes it away with `take`. The customer can pay with it, so it is like money.",
            |c: ToolCall, a: credit::Adjust| async move {
                credit::adjust(&c.state.records, &c.org, &a, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_gift_cards",
            "Gift cards with what they come to by status: waiting (for the payment), printed (on paper, not sold yet), scheduled, active, used, expired or cancelled. Codes are never shown, only their last four characters.",
            |c: ToolCall, a: Find| async move {
                giftcards::list(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::read(
            "list_gift_card_orders",
            "Gift card orders: the cards bought, given or printed together, with the buyer, the amount, whether it is paid, how the cards go out (email or print) and where that stands: waiting (for the money), scheduled, sent, printed, sold, cancelled or mixed. `counts` has how many each status has.",
            |c: ToolCall, a: Find| async move {
                giftcards::desk::list(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::read(
            "get_gift_card_order",
            "One gift card order (its purchase number, like GIFT-1001) with every card, how each goes out and its history.",
            |c: ToolCall, a: Id| async move {
                giftcards::desk::view(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::write(
            "resend_gift_card_order",
            "Emails every card of a gift card order again that was sent and can still be used, each with a new code; the old codes stop working.",
            |c: ToolCall, a: Id| async move {
                giftcards::desk::resend(&c.state.records, &c.org, &a.id, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_gift_card",
            "A gift card with its history and the other cards of the same purchase.",
            |c: ToolCall, a: Id| async move {
                giftcards::view(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::write(
            "issue_gift_cards",
            "Makes gift cards and emails their codes: for free, or sold in person when `method` says how they were paid.",
            |c: ToolCall, a: giftcards::Give| async move {
                giftcards::give(&c.state.records, &c.org, &a, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "record_gift_card_payment",
            "Records the money for a whole gift card purchase and emails the codes, or keeps them for their day. Of a printed card it sells only that card, and its code works from then on.",
            |c: ToolCall, a: CardPaid| async move {
                giftcards::pay(&c.state.records, &c.org, &a.id, &a.payment, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "resend_gift_card",
            "Emails a gift card again with a new code. The old code stops working.",
            |c: ToolCall, a: CardAgain| async move {
                let again = giftcards::Resend { email: a.email };
                giftcards::resend(&c.state.records, &c.org, &a.id, &again, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "cancel_gift_card",
            "Cancels a gift card nobody redeemed; with a `method`, it records that the money went back.",
            |c: ToolCall, a: CardStop| async move {
                giftcards::cancel(&c.state.records, &c.org, &a.id, &a.cancel, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_referral_report",
            "Which customers sent friends, how many of those bought, what was given for it and who sends the most. `status` is joined, rewarded or refused.",
            |c: ToolCall, a: Find| async move {
                referrals::report(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::read(
            "get_coupon",
            "A coupon with what it counts for (products, categories, brands, collections, a most, only first orders), how many orders used it, what they came to and what it gave away. The code itself is made in Marketing.",
            |c: ToolCall, a: Id| async move {
                coupons::one(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::write(
            "set_coupon_rules",
            "Chooses what a coupon counts for; nothing named is every product. Replaces the rules there were. Orders already placed keep their discount.",
            |c: ToolCall, a: CouponRules| async move {
                coupons::set_rules(&c.state.records, &c.org, &a.id, &a.rules, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_subscriptions",
            "What shoppers get again every few weeks, what comes next first, with how many are active, paused, failing and due within a week. `status` is active, paused, cancelled or failing (an order could not be placed).",
            |c: ToolCall, a: Find| async move {
                subscriptions::list(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::read(
            "get_subscription",
            "A subscription with its address, the day of the next order and its history.",
            |c: ToolCall, a: Id| async move {
                subscriptions::view(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::write(
            "change_subscription",
            "Pauses, resumes, skips the next one of or cancels a shopper's subscription, or changes how many, how often and where. The shopper gets an email about it.",
            |c: ToolCall, a: SubscriptionChange| async move {
                let r = &c.state.records;
                subscriptions::change(r, &c.org, None, &a.id, &a.change, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_carts",
            "Carts of shoppers who gave their email and did not order, with what waits in them and what came back after a reminder. `status` is open, reminded, ordered or stopped.",
            |c: ToolCall, a: Find| async move {
                carts::list(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::write(
            "send_cart_reminder",
            "Emails one shopper about the cart they left, at most once a day.",
            |c: ToolCall, a: Id| async move {
                carts::remind(&c.state.records, &c.org, &a.id, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "delete_test_orders",
            "Deletes every order that was placed while the shop page was in test mode. Real orders are not touched.",
            |c: ToolCall, _: Nothing| async move {
                let deleted = orders::clear_tests(&c.state.records, &c.org, &c.actor).await?;
                Ok(json!({ "deleted": deleted }))
            },
        )
        .confirmed(),
    ]
}

/// Where the shop delivers.
fn postcode_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_delivery_postcodes",
            "The postal codes the shop delivers to, with days and whether people there may pay on delivery. `status` is active, off or no-cod. Only in force when the settings say postcodesOnly.",
            |c: ToolCall, a: Find| async move { postcodes::list(&c.state.records, &c.org, &a).await },
        ),
        McpTool::write(
            "save_delivery_postcodes",
            "Adds or changes postal codes the shop delivers to.",
            |c: ToolCall, a: SavePostcodes| async move {
                postcodes::save(&c.state.records, &c.org, &a.list, &c.actor.email).await
            },
        ),
        McpTool::write(
            "import_delivery_postcodes",
            "Adds postal codes from a CSV text. Rows with a problem are answered and left out.",
            |c: ToolCall, a: PostcodeFile| async move {
                postcodes::import(&c.state.records, &c.org, &a.csv, &c.actor.email).await
            },
        ),
        McpTool::read(
            "suggest_postcodes",
            "Asks the AI for the postal codes of a city or area. Nothing is saved, and the AI can be wrong: show the list to a person before saving it.",
            |c: ToolCall, a: postcodes::Suggest| async move {
                postcodes::suggest(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
        McpTool::write(
            "delete_delivery_postcodes",
            "Takes postal codes off the list.",
            |c: ToolCall, a: Codes| async move {
                let deleted = postcodes::remove(&c.state.records, &c.org, &a.codes).await?;
                Ok(json!({ "deleted": deleted }))
            },
        )
        .confirmed(),
    ]
}
