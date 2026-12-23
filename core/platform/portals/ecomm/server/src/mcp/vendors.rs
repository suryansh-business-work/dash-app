//! Tools for the shop's sellers: applications, product requests, places, removals, commission offers and store
//! managers. Reads are open to the shop's staff; decisions are for owners and admins, who give the reason and confirm.

use super::{Id, Nothing};
use crate::own::Find;
use crate::team;
use crate::vendors::{
    self, Change, LinkAnswer, NewSeller, Review, RulesInput, bank, listings, offers, orders,
    payouts, places, removal,
};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;

/// The tools every member of the shop's staff may use.
pub const STAFF: [&str; 14] = [
    "get_seller_bank",
    "list_seller_payouts",
    "get_seller_payout",
    "get_seller_owed",
    "list_sellers",
    "get_seller",
    "list_seller_orders",
    "list_product_requests",
    "get_product_request",
    "list_seller_places",
    "list_seller_removals",
    "list_commission_offers",
    "get_seller_rules",
    "get_seller_removal",
];

#[derive(Deserialize, JsonSchema)]
struct Of<T> {
    /// The record's id.
    id: String,
    #[serde(flatten)]
    body: T,
}

#[derive(Deserialize, JsonSchema)]
struct SellerOrders {
    /// The seller's id.
    id: String,
    #[serde(flatten)]
    find: Find,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Connection {
    /// The seller's id.
    id: String,
    /// `courier` or `gateway`.
    which: String,
    answer: LinkAnswer,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Offer {
    /// The offer's id; leave it out to add one.
    id: Option<String>,
    offer: offers::Input,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Leave {
    /// The seller's id.
    vendor: String,
    /// The product to take away; left out, the whole seller leaves.
    product: Option<String>,
    /// Why it goes.
    why: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Manager {
    /// The email of a plain member of the organization.
    email: String,
    /// Make the member a store manager, or take it away.
    manager: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Owed {
    /// The seller's id.
    id: String,
    /// Only orders placed until the end of this day (`YYYY-MM-DD`); left out, every delivered order.
    #[serde(default)]
    until: String,
}

#[derive(Deserialize, JsonSchema)]
struct Payouts {
    /// Only this seller's payouts (an id); left out, every seller's.
    #[serde(default)]
    seller: Option<String>,
    #[serde(flatten)]
    find: Find,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_seller_payouts",
            "What the shop paid or pays its sellers, newest first: the orders each payout holds, the sales, the commission, the fee, what is paid (net) and its status (pending, processing, paid, failed, cancelled). `counts` has how many each status has.",
            |c: ToolCall, a: Payouts| async move { payouts::list(&c.state.records, &c.org, &a.find, a.seller.as_deref()).await },
        ),
        McpTool::read(
            "get_seller_payout",
            "One seller payout with every order in it, its money and what happened to it.",
            |c: ToolCall, a: Id| async move { payouts::show(&c.state.records, &c.org, &a.id, None).await },
        ),
        McpTool::read(
            "get_seller_owed",
            "What a seller is owed now: the delivered orders no payout holds yet, with the sales, the commission and what is left to pay.",
            |c: ToolCall, a: Owed| async move { payouts::owed(&c.state.records, &c.org, &a.id, &a.until).await },
        ),
        McpTool::read(
            "get_seller_bank",
            "The bank account a seller is paid into: holder, bank, code, the last four characters of the number and how its check went (verified, mismatch with the name the bank has, or unchecked with the reason). Null when none was given.",
            |c: ToolCall, a: Id| async move {
                vendors::view(&c.state.records, &c.org, &a.id).await?;
                bank::show(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::write(
            "check_seller_bank",
            "Gives the bank account a seller is paid into and has Integrations check it with the payout connection. Only the last four characters of the number are kept.",
            |c: ToolCall, a: Of<bank::NewBank>| async move {
                vendors::view(&c.state.records, &c.org, &a.id).await?;
                bank::save(&c.state.records, &c.org, &a.id, &a.body, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "create_seller_payout",
            "Pays a seller what is owed: every delivered order no payout holds yet (until a day, when given), less the commission and the fee. Finance is told so it can pay.",
            |c: ToolCall, a: Of<payouts::NewPayout>| async move { payouts::create(&c.state.records, &c.org, &a.id, &a.body, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "set_seller_payout_status",
            "Writes down what became of a seller payout: processing, paid (with the bank's reference), failed or cancelled (its orders are owed again).",
            |c: ToolCall, a: Of<payouts::Mark>| async move { payouts::mark(&c.state.records, &c.org, &a.id, &a.body, &c.actor).await },
        )
        .confirmed(),
        McpTool::read(
            "list_sellers",
            "Sellers with their status (draft, pending, changes, approved, rejected, suspended, removed), commission in percent, products and what they sold. `counts` has how many sellers each status has. Use status `pending` for the applications that wait for a decision.",
            |c: ToolCall, a: Find| async move { vendors::list(&c.state.records, &c.org, &a).await },
        ),
        McpTool::read(
            "get_seller",
            "One seller with the application (profile, address, papers, the terms they agreed to and when), what staff decided, its history, how it ships and is paid, and what it sold.",
            |c: ToolCall, a: Id| async move { vendors::view(&c.state.records, &c.org, &a.id).await },
        ),
        McpTool::read(
            "get_seller_rules",
            "The terms sellers agree to, how many papers an application needs and the days of notice before a removal.",
            |c: ToolCall, _: Nothing| async move { Ok(vendors::Rules::of(&c.state.records, &c.org).await?.json()) },
        ),
        McpTool::read(
            "list_seller_orders",
            "The orders with a seller's products, as the seller sees them: only their lines, what they earn after the shop's commission and whether they shipped.",
            |c: ToolCall, a: SellerOrders| async move {
                vendors::get(&c.state.records, &c.org, &a.id).await?;
                orders::list(&c.state.records, &c.org, &a.id, &a.find, true).await
            },
        ),
        McpTool::read(
            "list_product_requests",
            "What sellers ask for: new products and changes to theirs. Status `pending` waits for a decision. Oldest first.",
            |c: ToolCall, a: Find| async move { listings::list(&c.state.records, &c.org, &a, None).await },
        ),
        McpTool::read(
            "get_product_request",
            "One product request with what the seller typed and, for a change, the product as it is now.",
            |c: ToolCall, a: Id| async move { listings::show(&c.state.records, &c.org, &a.id, None).await },
        ),
        McpTool::read(
            "list_seller_places",
            "The places sellers ask to fetch parcels from, with their postal codes. Status `pending` waits for a decision.",
            |c: ToolCall, a: Find| async move { places::queue(&c.state.records, &c.org, &a).await },
        ),
        McpTool::read(
            "list_seller_removals",
            "Requests to take a product or a whole seller away, with how many open orders it touches. Status `requested` waits for a decision; `notice` waits for its day.",
            |c: ToolCall, a: Find| async move { removal::list(&c.state.records, &c.org, &a, None).await },
        ),
        McpTool::read(
            "get_seller_removal",
            "One removal with the open orders that hold it back.",
            |c: ToolCall, a: Id| async move { removal::show(&c.state.records, &c.org, &a.id).await },
        ),
        McpTool::read(
            "list_commission_offers",
            "The offers that lower the shop's commission for some or all sellers for a time.",
            |c: ToolCall, _: Nothing| async move { offers::list(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "add_seller",
            "Adds a seller: the email of a plain member of the organization who has the Ecomm portal. They can open only the seller pages. The commission is in percent (10 when left out). The seller then fills in the application.",
            |c: ToolCall, a: NewSeller| async move { vendors::add(&c.state.records, &c.org, &a, &c.actor).await },
        ),
        McpTool::write(
            "review_seller",
            "Decides an application or changes a seller's standing: approve (from pending), changes (gives it back), reject, suspend (hides their products) or reinstate. A note for the seller is needed for everything except approving. The seller is told by email.",
            |c: ToolCall, a: Of<Review>| async move { vendors::review(&c.state.records, &c.org, &a.id, &a.body, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "change_seller",
            "Changes a seller's name, the commission in percent, whether the shop shows them (off hides every product they have), the logo (an https address) and the words (`about`) of their page on the shop, or the note staff keep to themselves.",
            |c: ToolCall, a: Of<Change>| async move { vendors::change(&c.state.records, &c.org, &a.id, &a.body, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "answer_seller_connection",
            "Answers a seller's own courier or payment gateway: approve, reject or disconnect. Only settings are kept here; keys stay in Integrations.",
            |c: ToolCall, a: Connection| async move { vendors::answer_link(&c.state.records, &c.org, &a.id, &a.which, &a.answer, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "set_seller_rules",
            "Changes the terms sellers agree to (a new text makes them agree again), how many papers an application needs and the days of notice before a removal.",
            |c: ToolCall, a: RulesInput| async move { vendors::save_rules(&c.state.records, &c.org, &a, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "review_product_request",
            "Decides a product request: approve (makes the product, or changes it; `publish` puts a new product on sale at once, else it stays a draft; `commission` is this product's percent), changes (gives it back) or reject. A note is needed unless approving.",
            |c: ToolCall, a: Of<listings::Decide>| async move { listings::decide(&c.state.records, &c.org, &a.id, &a.body, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "review_seller_place",
            "Decides a place of a seller: approve (makes a warehouse of the shop and counts its postal codes at the checkout), changes or reject. A note is needed unless approving.",
            |c: ToolCall, a: Of<places::Decide>| async move { places::decide(&c.state.records, &c.org, &a.id, &a.body, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "start_seller_removal",
            "Starts the removal of a product of a seller, or of the whole seller, with a reason. It waits for approve_seller_removal.",
            |c: ToolCall, a: Leave| async move {
                let v = vendors::get(&c.state.records, &c.org, &a.vendor).await?;
                let ask = removal::Ask { product: a.product, reason: a.why };
                removal::request(&c.state.records, &c.org, &v, &ask, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "review_seller_removal",
            "Agrees to a removal (`approve`, with the days of notice; the shop removes it when they are over and no open order holds it back) or says no (`reject`, with a note).",
            |c: ToolCall, a: Of<removal::Decide>| async move { removal::decide(&c.state.records, &c.org, &a.id, &a.body, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "cancel_seller_removal",
            "Takes back a removal that has not happened yet.",
            |c: ToolCall, a: Id| async move { removal::cancel(&c.state.records, &c.org, &a.id, None, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "save_commission_offer",
            "Adds or changes an offer that lowers the commission (in percent) for all sellers or the ones named, between two days. A sold line pays the lowest of the seller's own commission and the offers of the day it was ordered.",
            |c: ToolCall, a: Offer| async move { offers::save(&c.state.records, &c.org, a.id.as_deref(), &a.offer, &c.actor).await },
        )
        .confirmed(),
        McpTool::write(
            "delete_commission_offer",
            "Deletes a commission offer; lines sold under it count at the usual commission from then on.",
            |c: ToolCall, a: Id| async move { offers::delete(&c.state.records, &c.org, &a.id, &c.actor).await },
        )
        .confirmed(),
        McpTool::read(
            "list_store_managers",
            "The people who open the shop, with who is a store manager and who is a seller. Owners and admins only.",
            |c: ToolCall, _: Nothing| async move { team::list(&c.state.records, &c.org, None).await },
        ),
        McpTool::write(
            "set_store_manager",
            "Makes a plain member of the organization a store manager (who may do what owners and admins do in the shop), or takes it away.",
            |c: ToolCall, a: Manager| async move { team::set(&c.state.records, &c.org, &a.email, a.manager, &c.actor).await },
        )
        .confirmed(),
    ]
}
