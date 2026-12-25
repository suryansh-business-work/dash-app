# Ecomm portal

`ecomm.dashapp.cloud`: the shop of an organization. Staff keep products with variants and stock, collections, orders from
payment to delivery, returns and refunds, customers, reviews, loyalty points, store credit, gift cards, friends who were
sent, carts left behind, subscriptions, warehouses, the postal codes the shop delivers to, occasions that dress the shop up and, if the shop wants them, other sellers (the marketplace side). Shoppers browse and
order on the shop page at `/p/:org`, as a guest or with an account, once the organization opened it in the shop settings.

- `portal.json`: the records. Products, stock movements, orders, payments, returns, customers, reviews and loyalty
  entries, collections, back-in-stock requests, coupons and notices (emails) are `"writes": "extension"`; categories,
  brands, filters, shop pages, shipping rates and tax rates are plain lists. Product types,
  sales channels, payment methods, stock reasons, cancel reasons, return reasons and couriers are option lists, so every
  organization has its own.
- `server/`: the `portal-ecomm` crate. `routes.rs` the API, `mcp.rs` the MCP tools (both call the same functions),
  `products.rs` (`products/shape.rs` variants and page texts), `stock.rs`, `pricing.rs` the sums of an order, `orders.rs`
  (`orders/steps.rs` payments, status, refunds, cancelling), `online.rs` paying at the gateway (`online/back.rs` refunds through it, `online/desk.rs` the log and the clock), `phones.rs` the code before paying at the door, `parcels.rs` couriers (`parcels/shape.rs` size, prices and news, `parcels/packs.rs` what lies where, `parcels/desk.rs` parcels that need somebody and many orders at once, `parcels/gift.rs` gift cards on paper, `parcels/line.rs` how the courier connection stands), `warehouses.rs`, `remittances.rs` money collected at the door, `activity.rs` what happened with a product, `returns.rs` (`parcels/back.rs` the courier that fetches one), `sections.rs` what stands on the first page and over the deals (`store/sections.rs` as shoppers see it), `pictures.rs` its pictures, `menus.rs` the shop's own links, `customers.rs` (customers and points),
  `reviews.rs`, `collections.rs`, `coupons.rs`, `bulk.rs` changes to many products and the parcel file, `alerts.rs` back in
  stock, `accounts.rs` shoppers who sign in, `passwords.rs` their passwords, `credit.rs` store credit, `giftcards.rs` (`giftcards/online.rs` paying one at the gateway), `referrals.rs`, `carts.rs` carts left
  behind, `bags.rs` the cart and saved products of an account, `subscriptions.rs`, `postcodes.rs`, `own.rs` the collections these keep beside the records, `notices.rs` the emails, `store.rs` the public API (`store/catalogue.rs` lists and product pages,
  `store/checkout.rs` cart and checkout, `store/pay.rs` the payment of an order, `store/mine.rs` a shopper's own order, `store/account.rs` the account, `store/head.rs` what search engines read), `settings.rs`, `dashboard.rs`, `ai.rs` the texts of products and shop pages, `guard.rs` the rules of the plain lists,
  `money.rs` whole minor units, `tx.rs` transactions, `team.rs` store managers, `vendors.rs` sellers (`vendors/` listings, places, orders, removals, offers and `routes.rs`).
- `web/`: the pages in `web/src/` (`custom.tsx` lists them): dashboard, `orders/`, `online/` (payments at the gateway), `shipping/` (parcels that need somebody, money at the door, warehouses), `returns/`, `products/`, stock,
  customers, loyalty, reviews, collections, coupons, back in stock and settings; `page/` arranges the first page, the deals page, the menu and the footer; `print/` has labels with barcodes, gift cards on paper and the print window; `programs/` has store credit, gift cards, friends,
  subscriptions, carts and postal codes; `vendors/` has the Sellers section (staff), My seller pages (a seller) and `TeamPage.tsx` the store managers. Payments, categories, brands, filters,
  emails and rates are the standard lists; shop pages are one too, with a button for the AI. `web/src/store/` is the shop page (`Language.tsx` its language); `main.tsx` opens it for `/p/:org`. Its texts go through `t()`, `tn()` and `msg()`; the pages of staff do not yet.

## How it works

- **Money** is counted on the server in whole minor units (paise, cents), never with floats; the currency is the
  organization's. Callers may send a quote for the same sums without saving anything. An order costs its items, minus
  the discount, minus points, plus shipping, rounded to whole units when the shop wants that. Prices include tax or not,
  by a setting; tax is worked out per line and shipping can have its own.
- **Stock** changes in the same MongoDB transaction as the order, return or count that moves it, and every change is a
  stock movement with its reason and the balance after it. Two orders cannot sell the same last piece. A product can
  allow selling without stock, or not be counted at all.
- **Order status**: `pending`, `paid`, `packed`, `shipped`, `delivered`, only forward; `cancelled` until it is sent.
  Unpaid orders move on only when they are paid on delivery. Cancelling puts stock (by a setting) and points back. What
  was ordered can change while the order is pending, the address until it is sent. Every step is on the timeline.
- **Parcels** (off until the shop turns them on): the order page asks the couriers for their prices, books one, gets the label, says
  where the parcel is and calls it back before it is fetched. The courier's account is in Integrations; this portal only asks
  with events and waits for the answer. Weight and size come from the products, pieces stacked on each other, with the shop's usual
  weight and box for what a product does not say; staff can correct both before asking. A parcel is booked once, also when two people press at once; after it is
  cancelled, or when the courier said no, it can be booked again. Prices count for a day and only for the order as it was. While a parcel is with a
  courier the order cannot be cancelled and its address cannot change. Booked makes an order `packed`, fetched `shipped`, delivered `delivered`, never
  back; late or repeated news changes nothing. Cancelling an order whose parcel is booked asks the courier first: the order is
  cancelled as soon as the parcel is, and stays when the courier says no. When a delivery fails or a parcel comes back, the team's address gets an email. Shoppers
  see the status, the courier, the expected day and the places on their order.
- **Warehouses**: a product names the one it lies in; what names none lies in the main one. An order with products of two warehouses goes out in
  two parcels, each with its own prices, courier, label and news: the first has the order's number, the next ones add to it (`ORD-1001-2`). The order is `shipped`
  when all were fetched and `delivered` when all arrived; cancelling it asks for every booked parcel first. A shop without warehouses works as before, from the address in the settings. A courier
  has to know where to fetch: Integrations is asked to register the address (kind `pickup`) and the page says how that went; an address that changed has to be registered again.
- **Parcels that need somebody** (not booked, booked and not fetched for too long, not delivered, coming back) stand in one list, the oldest first. When every parcel of an order came back undelivered, the order closes as a cancelled one by itself: goods back in stock (when the settings say so for cancelled orders), money back through the gateway (when refunds are automatic; else the team is asked to). A failed delivery is answered
  with another try (a day and a word for the courier) or the way back. The couriers are asked through Integrations, which has to know the kinds `retry` and `return`.
- **The courier connection**: the Parcels page says how the connection in Integrations stands and, when its wallet runs low, how much was left. Integrations
  tells an amount only then, so a wallet with enough money shows none.
- **Many orders at once**: book the recommended courier, open their labels, and print invoices, packing slips, address labels and the list for the courier.
- **Money at the door**: an order paid on delivery is on its way, with the courier or received. Writing a payout of the courier down
  pays all of its orders or none, also when two people do it at once; what the courier kept as a fee is kept with the payout.
- **Paying online** (off until the shop turns it on): the shopper pays on the page of the organization's own gateway (Razorpay or Stripe), which is
  connected in Integrations; this portal never sees a key or a card. It asks Integrations with an event for a page over what the order still costs
  (the server's own sum, after store credit) and sends the shopper there. The order is placed before that and holds its stock, coupon, points and credit, but it is *quiet*:
  no other portal, mail or message hears of it until the money is there. Only `integrations.payments.updated` makes it paid; the address the shopper comes back to
  proves nothing and only makes the server ask the gateway at once.
  An order has one open page at most, and a payment counts once by the gateway's number, however often or late the news comes. Who does not pay within the minutes of
  the settings, or says so, has the order cancelled and everything given back. Money that comes after that is still written down, and goes back by itself (setting `auto`) or the team
  gets an email. An amount or currency that does not fit its order is not counted: it waits under "Needs a look".
- **Online payments** is the log: every try and every refund with the gateway's numbers, its state and its history. What got no answer is asked about again by a clock.
- **Refunds** are never more than what was paid. Back "to the card or account it came from" the gateway sends the money, when a person says so (`ask`, the usual
  setting) or also by itself when an order is cancelled (`auto`). The amount is taken from the order the moment it is asked for, so nobody (also not Finance's queue of refunds) gives it back a second time; when
  the gateway does not make it, it is there again, the team gets an email and an owner can send it once more under a new number.
  A refund somebody made in Finance or at the gateway itself is counted once too. With `off`, and for every other way, a refund is only written down and the money is sent elsewhere.
- **A code before paying at the door** (a setting: none, SMS or WhatsApp): Communications sends it to the number of the order and checks it on its own page; this portal only hears
  that it was right. It counts for this browser's order and this number, for a while. A subscription that is paid at the door needs it too, and again for another number. A number gets a few codes an hour at most. Phone numbers are kept with their country code; a setting adds the shop's own.
- **WhatsApp** is sent by Communications alone, from its ready scenarios that listen to `ecomm.orders.*`: an order counts as placed once it is paid or paid at the door, so nothing is sent too early or twice.
- **Returns** are for delivered orders, within the days the shop sets; later ones need an owner or admin. `requested`,
  `approved`, `received`, then `refunded` or `closed` (without a refund); or `rejected`. Receiving says how many pieces go back on the shelf; the refund is
  at most what the pieces cost the customer. The customer can add up to five photos; the browser makes them small enough first, and a photo belongs to its order, so no other return can take it.
- **A courier for a return**: while a return is approved and its goods are not here, staff ask for prices, book a courier that fetches the goods at the customer, follow it and call it
  back. The courier knows it by the number of the return, which no order has. Integrations gets the kind `book-return`; the address is the customer's, where it goes is the warehouse of the goods or the shop. The
  customer gets an email and sees the day, the courier and the label on their order. That the parcel is back at the shop changes neither the return nor its refund: staff still take the goods in.
- **First page and deals page**: sections that owners and admins put in order, turn off, copy and give a first and last time: slides, banners, products (chosen, a collection, a category, bestsellers, new,
  reduced, featured), a sale with a countdown, categories, brands, reasons to buy, text and free delivery. The preview is drawn by the same code as the shop page. Changes are saved together;
  who saves over somebody else's change is told. A first page without sections shows the usual rows. Pictures are seen by shoppers only while a section shows them.
- **Menu and footer**: the shop's own links, to a page of the shop or another website, after the categories and pages that show there by themselves.
- **Invoice for the customer**: who can prove the order (signed in, its key, or email and phone) opens and prints the same invoice as staff, without the notes and history of the desk. A cancelled order has none.
- **A page written by the AI** is kept turned off, with gaps in square brackets where a fact is missing.
- **The shop as an app**: every shop has its own manifest, so a phone can keep it with the shop's name and logo. Nothing works offline.
- **Products** go on sale when they have a price and what the settings ask for (photo, category, description, stock, tax code, weight and size of every variant, a warehouse).
  Up to 60 variants over the product's options; SKUs are unique and made when left empty. A variant can have a batch with the day
  it was made and the day it keeps until, and a smallest and largest number for one order. Past that day it is not sold on the shop page; the stock page
  lists what is past or near it. Labels with the name, price and code, as a barcode (Code 128), a QR code or both, are
  printed from a product or for the ticked lines of the stock page.
- **Collections** hold products chosen by hand in an order, or everything on sale that fits rules (category with all
  under it, brand, type, tags, price, percent off, featured, in stock). They can have a first and last day.
- **Filters** are the shop's own (Material, Fit); a product takes values from them and shoppers narrow lists by them.
- **Coupons** are made in Marketing and copied here by events. Whether a code counts (dates, smallest order, total uses,
  uses per person by email or phone) is decided in the order's transaction. Here the shop says what a code
  counts for: products, categories with all under them, brands, collections, at most an amount off, only a first order. A coupon takes the place of a typed discount
  and goes on counting for its order when that changes.
- **Pay on delivery** can have a charge, a smallest and largest order, and postal codes where it is not offered. **Pay
  afterwards** shows the shop's own note on how to pay; an order nobody paid can be cancelled by itself after some days.
- **A shopper's order** is found with its number and the email or phone number, with the address and contact covered. Cancelling,
  sending back and reviewing need the random key the browser made at the checkout (kept here only as a hash), or both the email and the phone.
  Wrong details and an unknown number get the same answer. Public writes are rate limited and have a trap for robots.
- **Cart, saved products and contact details** of a guest stay in the browser; prices, stock and totals always come from
  the server, and a checkout sent twice with the same key is one order. When somebody signs in, their cart and saved products join those of the account (a
  variant in both counts once, with the larger number), and from then on every device has the same. Signing out empties the browser, not the account. A cart nobody touches for 400 days is forgotten.
- **Free delivery**: the cart says how much is missing for it, from the shipping rates that have such an amount. While the address is not known and not
  every place has one, it says "to some places".
- **Seller pages** (`/p/:org/sellers/:slug`, `store/sellers.rs`): an approved seller the shop shows has a page with their name, logo, words about them, website, since when they sell, the stars of their products' reviews and their products. The slug comes from the name. A product says who sells it and links there; the page has its own head and is in the sitemap. Staff change the logo (an https address) and the words; the seller gives them in the application.
- **Deals** (`/p/:org/deals`): everything that costs less than before, with a tab for each step of the settings that has products (10, 20 and 30% off at first).
- **Search engines and messengers** get every page with its title, description, share picture, one address and the facts of schema.org already in it
  (product with price, stock and stars, breadcrumbs, questions, the shop itself); the page then works as before. A product or page that is gone answers 404.
  `/p/:org/sitemap.xml` lists what is worth finding; its address is for the shop's owner to give to the search engines, because `robots.txt` names no organization.
  Carts, accounts, searches and a shop in test mode ask not to be found.
- **Emails** about orders, returns and refunds are `notices`, written in the same transaction as what they tell about, only when
  the shop turned them on. One also says that the courier comes today, another that the courier could not hand the parcel over. Back-in-stock emails go out within 15 minutes after a product is back.
- **Loyalty points** (off until the shop turns them on) are earned once an order is delivered and paid, and taken back with a refund. Every change
  is an entry with its balance. In the shop's app the customer uses them at the checkout by themselves, by the shop's own rules (the fewest at once, the most of an order in percent);
  on the shop page they ask the shop. In test mode none are used.

- **Accounts** (off until the shop turns them on): a shopper signs in with a code of six digits from an email, or with a password.
  The code counts 10 minutes and five tries, at most five are sent to an address in an hour, and the answer is the same
  whether the shop knows the address or not. Codes and sessions are kept as hashes; a session is an HttpOnly cookie of this
  shop's address, lasts 30 days and has nothing to do with the sign-in of staff. Because of the cookie the account works on
  the shop page of DashApp, not on another website that uses the public API. A shop can ask everybody to sign in to order.
  **A password** is set only together with a code from the email, also when it is forgotten or changed. Then every session of the account ends and the
  shopper gets an email about it. It has 10 to 200 characters and is kept as a slow hash (scrypt). A wrong password, an account without one and an
  unknown address get the same answer after the same work. An address has ten tries in an hour; the code works all the same.
- **Language**: the shop page can be read in the languages the organization has in the Localization portal. The shopper picks one at the top, and the browser keeps
  it; before that it is a language of the browser, else the organization's default. What the shop wrote itself, emails, page titles for search engines and messages without a translation stay as they are.
- **Store credit** is a log that is only added to; what is left stands on the customer and changes in the same
  transaction, so two checkouts at once cannot spend the same credit. Credit can end after some days; what ends first is
  used first. What an order paid with credit goes back as credit when it is cancelled or refunded; money can also be
  given back as credit, when the shopper asks for it or staff choose so.
- **Gift cards**: shoppers choose an amount and a design, and pay online, or as the shop's note says. The codes go out by
  email once the gateway has the money or staff write the payment down (or on the day that was chosen). Money that comes for cards that were
  cancelled or already paid is written down, and the team is told to give it back. Staff can also give or sell cards. Only a hash and the
  last four characters of a code are kept, so sending it again makes a new code. A card is used once, as a whole, into the
  store credit of who signed in with it; after five wrong codes an account has to wait.
  **Cards on paper** are made in a batch of up to 100. Their codes are shown once, to print them; a code works only after staff wrote down the payment of that card, so one taken from the shelf
  is worth nothing. A bad print is cancelled together. No MCP tool makes them, because the codes would stay in a chat.
  **Gift card orders** (`giftcards/desk.rs`, the Orders button of Gift cards): the cards bought, given or printed together are one order, with who sent it, for whom, the amount, whether it was paid, how it goes out (by email, on paper or both) and where it stands (waiting for payment, goes out later, sent, printed, sold on paper, cancelled, mixed). A manager can send the codes of an order's emailed cards again (each gets a new code).
  **A courier takes cards on paper** (`parcels/gift.rs`): once every card of the order is sold, staff give an address, and an email if somebody should hear of it, ask for prices and book, as with an order. The cards of an order go in one parcel. The news stands in the history of the cards.
- **Friends**: every account has a code and a link. Who signs up with it counts as the friend of one customer; that customer
  gets store credit or a coupon once, when the friend's first order that is large enough was delivered and paid. A friend with the
  same phone number as the customer does not count. A later return does not take the reward back.
- **Subscriptions** (off until the shop turns them on, and then per product): a signed-in shopper gets a variant again every few weeks, of the numbers the shop offers, a
  little cheaper if the shop wants that. On the day the shop either places an order that is paid at the door, places one that is paid online (the shopper gets a link and has three days for it; the gateways here keep no card to charge by itself) or writes that it is time to order, as the shopper chose. The
  subscription moves on in the same transaction, so two servers order once. After three orders in a row that could not be placed or were not paid it pauses and the shopper hears why. Shoppers change how many and
  how often, pause, skip and cancel, or put the next one in the cart themselves; staff can change, pause, skip and cancel too.
- **Carts left behind** are kept only of shoppers who signed in or typed their email at the checkout, for 90 days. As many
  reminders as the shop sets go out by themselves, after the hours the shop sets; staff can send another one, at most once a day. A small note on the shop page can also tell shoppers that their cart waits. Every reminder has a
  link to say no more.
- **Postal codes** (if the shop delivers only to a list): days until it arrives and pay on delivery per code; typed, read from CSV, or
  suggested by the AI for a place and picked by a person.
- **Test mode**: orders of the shop page are marked as tests and are paid with a pretended payment. They move no stock, points or credit, use
  no coupon, are left out of the dashboard and can be deleted together.
- **Sellers** (the marketplace side; off until the first seller is added, the shop works the same without it). A seller is a plain member of the organization with the Ecomm portal plus a seller record; the portal limits that login to the page `seller` (a "who may do what" limit), so the engine's record pages stay closed to them and every seller route finds their own seller from their login. The application is four steps (business, address, papers, the terms with a consent that names the version); it can be kept for later. Staff approve, ask for changes, turn down, pause and bring back (a pause hides the seller's products; the products come back with the seller). A new product or a change to one is a *request* that staff approve; nothing in the shop changes before. A seller's *place* (where parcels leave from, with the postal codes it delivers to) becomes a warehouse of the shop when approved, so parcels split by seller; a cart with a seller's product is refused at the checkout when the code is not on its list. The seller sees only their own lines of an order (not the buyer's email), says packed or shipped (forward only, only while paid or paid at the door), and the order gets a note. Sellers get emails (`vendors/news.rs`) with their own lines of an order that may go out, that was called off, and whose parcel failed, comes back, came back or was lost. The commission is worked out per line when the seller's figures are read: the product's own, else the seller's, lowered by the *commission offers* that held on the day of the order (an offer never raises it). A removal (a product or the whole seller) is asked for, answered, waits out the notice days and any open order, then the clock deletes or archives it. A seller can name an own courier or gateway (settings only: a name, a tracking address, a note; keys stay in Integrations) that staff answer. *Payouts* (`vendors/payouts.rs`): what a seller is owed is every delivered order of theirs no payout holds, their lines less the commission; a manager pays it (with a fee the shop keeps for the transfer and an optional last day), each order is settled once (`_shop_vendor_settled`), the payout is told as `ecomm.vendor-payouts.created` so Finance makes a payout record of it, and Finance's `finance.payouts.updated` of that record moves it on (approved or processing: on its way; paid with the reference; failed or rejected). Staff can also mark it on its way, paid (a reference is needed), failed or cancelled (its orders are owed again). A seller reads what is owed and their own payouts under Payouts. *Bank account* (`vendors/bank.rs`): the seller (or a manager for them) gives the account they are paid into; the shop keeps the holder, bank, branch code and the last four characters of the number, and asks Integrations to check it (`ecomm.connection-requests.created`, kind `bank.verify`, answered by `integrations.connection-answers.created`): checked, another name at the bank, or not checked with the reason. Staff see and decide all of it under Sellers; a *store manager* (members chosen by owners and admins under Store managers) can do in the shop what admins do, nothing else.
- **Occasions** are a plain list with a first and last day: a greeting, announcement, colour, picture, logo and an effect over the page.

## API (`/api/o/:org/shop/...`)

Any member of the organization with this portal is shop staff. (M) is for owners and admins.

| Route | What it does |
| --- | --- |
| `GET dashboard?days=7\|30\|90\|365&offset=` | Sales against the period before, what waits to be done, top products, low stock, sales per day, status, channel and payment. |
| `GET settings`, `PUT settings` (M) | How the shop works; only what is sent changes. |
| `POST products`, `GET/PUT products/:id`, `DELETE` (M) | A product with options, variants, photos and page texts. |
| `POST products/status` | `{ ids, status }`, up to 100; answers what became of each. |
| `POST products/bulk` | `{ ids, category?, brand?, parcel? }`, up to 100: files products and sets the parcel of every variant. |
| `GET parcels`, `POST parcels` | Weight and size of every variant as CSV; read it back as `{ csv }`, with a reason for each row left out. |
| `POST collections`, `GET/PUT/DELETE collections/:id` | `{ values, products }`: a collection by rules or with chosen products. |
| `POST collections/preview` | What rules would find, before saving. |
| `POST alerts/send` | Writes now to those whose product is back (`{ product? }`). |
| `POST products/:id/duplicate`, `POST products/:id/describe` | A draft copy; texts suggested by the AI (saves nothing). |
| `GET warehouses`, `POST warehouses` (M), `PUT/DELETE warehouses/:id` (M) | Where products lie and parcels are fetched; one is the main one. One in use cannot be deleted. |
| `POST warehouses/:id/register` (M) | Asks the courier, through Integrations, to know the address. |
| `GET stock?q=&only=low\|out\|expiring`, `POST stock` | Levels per variant; pieces in or out, or a count, for several lines at once. |
| `POST orders`, `POST orders/quote` | Place an order; work out what it would cost. A `reference` cannot be used twice. |
| `GET/PUT orders/:id` | By id or number; `PUT` while it is pending. `POST orders/:id/quote` prices the change. |
| `POST orders/:id/contact`, `status`, `payments`, `notes` | Contact and address, the next step, money received, a note. |
| `POST orders/:id/parcel/...?n=` | Which parcel of an order with several is meant; the first when left out. |
| `POST orders/:id/parcel/rates` | Asks the couriers for prices; `{ weight, length, width, height }` (grams, cm) only where it differs. |
| `POST orders/:id/parcel/retry`, `return`, `done` | Answers a delivery that failed: `{ date?, note? }`; `done` takes it off the list. |
| `GET shipping?status=booking\|pickup\|delivery\|back` | Parcels that need somebody, with how many of each, and how the courier connection stands (`courier`). |
| `POST shipping/book`, `labels`, `papers` | `{ orders }`, many at once: books the recommended courier, gives or asks for labels (each order answers for itself), everything printed papers say. |
| `GET cod?status=&days=`, `GET cod/payouts`, `POST cod/payouts` | Orders paid at the door by where their money is; payouts of couriers; `{ orders, received?, method, reference, date?, note }` writes one down. |
| `GET coupons/:id`, `PUT coupons/:id` (M) | A coupon with what it brought; what it counts for. |
| `GET products/:id/activity` | 30 days of a product: opened, sold, moved, and who changed what. |
| `POST orders/:id/parcel/book`, `label`, `track`, `cancel` | Books `{ courier }` from the prices (else the recommended one); a new label, where it is, call it back. The answer shows in `parcel` of the order once `waiting` is null. |
| `POST orders/:id/refunds` (M), `POST orders/:id/cancel` | Money given back; cancel (a refund with it is (M)). The method `original` sends it back through the gateway; `toOriginal` of the order is the most that can. |
| `GET online?status=open\|paid\|failed\|review\|refunds\|refund-failed`, `GET online/:id` | Every try to pay online and every refund through the gateway, with its history. |
| `POST online/:id/check`, `POST online/:id/retry` (M) | Asks the gateway how it stands now; sends a refund it did not make once more. |
| `POST returns`, `GET returns/:id`, `POST returns/:id/status` | Open a return (`late` is (M)), approve, reject, receive. |
| `POST returns/:id/refund` (M) | The money for a received return. |
| `POST customers`, `GET/PUT customers/:id`, `DELETE` (M) | Customers; only one who never ordered can be deleted. |
| `POST reviews`, `POST reviews/:id`, `DELETE reviews/:id` (M) | Add a review, show or hide it and reply. |
| `GET loyalty`, `POST loyalty` (M) | The points program; give or take points. |
| `GET credit`, `POST credit` (M) | The store credit log with its figures; `{ customer, amount, take, note, until? }` gives or takes. |
| `GET gift-cards`, `GET gift-cards/:id`, `POST gift-cards` (M) | Cards and their story; `{ card, method, reference }` gives or sells new ones. |
| `POST gift-cards/:id/payment` | Writes the payment down for the whole purchase and sends its codes. |
| `POST gift-cards/:id/send` (M), `cancel` (M) | A new code to an address (the old one stops working); cancel, with the money given back. |
| `GET gift-card-orders`, `GET gift-card-orders/:id`, `POST gift-card-orders/:id/resend` (M) | Gift card orders by status, with how each card goes out; sends the emailed codes again. |
| `POST gift-card-orders/:id/parcel/rates`, `book`, `label`, `track`, `cancel` | The courier that takes cards on paper; `rates` takes `{ parcel, address, email }`. |
| `POST gift-cards/print` (M) | `{ amount, quantity, note }`: cards to print. The answer has their codes, once. |
| `POST returns/:id/parcel/rates`, `book`, `label`, `track`, `cancel` | The courier that fetches a return, as with an order; `rates` also takes the `address` where the goods are. |
| `GET sections/:page`, `PUT` (M), `POST sections/:page/preview` | What is arranged on `home` or `deals`: `{ version, sections }`; the preview answers what shoppers would see. |
| `GET menus`, `PUT menus` (M) | The shop's own links: `{ version, header, footer }`. |
| `GET places`, `GET pictures/:id` | Where a link can lead; a picture of a section before it is saved. |
| `POST pages/write` | `{ title, notes }`: the AI writes a page, which stays turned off. |
| `GET referrals` | Friends, what they bought, what was given for them and who sends the most. |
| `GET subscriptions?status=`, `GET/POST subscriptions/:id` | Subscriptions, what comes next first; change, pause, skip or cancel one. |
| `GET carts`, `POST carts/:id/remind` | Carts left behind; one more reminder. |
| `GET postcodes`, `POST postcodes` (M), `POST postcodes/delete` (M) | The list; `{ list }` adds and changes, `{ codes }` deletes. |
| `POST postcodes/import` (M), `POST postcodes/suggest` (M) | `{ csv }`, with a reason for each row left out; `{ place }` asks the AI (saves nothing). |
| `GET seller`, `GET seller/dashboard`, `PUT seller/application`, `POST seller/application/submit` | A seller: their record with the terms; the figures; keep the application; send it (`{ accept, version }`). |
| `GET seller/orders`, `GET seller/orders/:id`, `POST seller/orders/:id/ship` | The seller's own lines and share; `{ status: packed or shipped, courier, tracking, note }`. |
| `POST seller/orders/:id/parcel/:what?n=`, `POST seller/orders/:id/address`, `POST seller/orders/:id/cancel` | When the shop lets sellers use its couriers (`couriers` of the rules, off at first): `rates`, `book`, `label`, `track`, `cancel`, `retry` and `return` of a parcel that is fetched at an approved place of theirs and holds only their products; `{ address }` and `{ note }` for an order that is all theirs (`vendors/sending.rs`). A courier's news also moves the seller's own part to packed and shipped. |
| `GET seller/products`, `GET seller/products/:id`, `GET seller/lookups` | The seller's products, one as the form needs it, categories, brands and approved places. |
| `POST seller/products/:id/stock`, `PUT seller/products/:id/on-sale` | What a seller changes without asking: `{ lines: [{ variant, change or count }], note }` of their own product; `{ on }` takes it off the page for a while (`paused`) and puts it back. What the shop took off only the shop puts back. |
| `GET/POST seller/listings`, `GET/PUT seller/listings/:id`, `POST seller/listings/:id/withdraw` | Product requests (`{ product?, input }`: texts, up to 12 photos, options, and variants with their parcel; what is wrong is said at once); send one again after changes were asked for; take it back. |
| `GET/POST seller/places`, `PUT/DELETE seller/places/:id`, `PUT seller/connect/:which`, `GET/POST seller/removals`, `POST seller/removals/:id/cancel` | Places with postal codes; own courier or gateway (`courier` or `gateway`); removals. |
| `GET vendors`, `POST vendors` (M), `GET/PUT vendors/:id`, `POST vendors/:id/review`, `POST vendors/:id/logins` (M) | Sellers; add one; the seller; `{ decision: approve, changes, reject, suspend, reinstate, note, commission }`; `{ email, add }`. |
| `GET/PUT vendors/rules`, `PUT vendors/:id/connect/:which`, `GET vendors/:id/orders` | The terms and what is asked of a seller; answer an own courier or gateway; a seller's orders with the buyer's email. |
| `GET listings`, `GET listings/:id`, `POST listings/:id/review` | Product requests; with the product as it is now; `{ decision, note, commission, publish }`. |
| `GET vendors/:id/bank`, `PUT vendors/:id/bank` (M), `GET seller/bank`, `PUT seller/bank` | The bank account a seller is paid into; `{ holder, bank, code, number }` keeps it without the number and has Integrations check it. |
| `GET vendors/:id/owed?until=`, `POST vendors/:id/payouts` (M), `GET vendor-payouts`, `GET vendor-payouts/:id`, `POST vendor-payouts/:id/status` (M), `GET seller/owed`, `GET seller/payouts`, `GET seller/payouts/:id` | Seller payouts: what is owed; pay (`{ fee, until, note }`); the payouts; `{ status: processing, paid, failed, cancelled, reference, note }`; the seller's own. |
| `GET seller-places`, `POST seller-places/:id/review`, `GET/POST removals`, `POST removals/:id/review`, `POST removals/:id/cancel` | Places and removals waiting for staff; decisions; staff start a removal (`{ vendor, product?, reason }`). |
| `GET/POST offers`, `PUT/DELETE offers/:id` | Commission offers (M to change). |
| `GET team`, `PUT team/:email` (admin) | Members and whether they are store managers; `{ manager }`. |
| `POST test-orders/delete` (M) | Every test order with its returns and payments. |

The lists take `q`, `status`, `customer`, `page` and `pageSize`.

Lists of records (search, filters, export) are the engine's `/api/o/:org/m/:module`. Shipping and tax rates change only
for owners and admins there, also in a workflow; a category, brand or tax rate in use cannot be deleted.

## Public API (`/api/public/shop/:org/...`)

No session; any origin, so an organization's own website or app can use it too. Everything is 404 while the shop page is off.

The organization's phone app sends the header `x-customer-session` of a sign-in at the Customers portal. It opens the shop's account
of that person on every route that knows accounts, also when the shop page itself has none; a wrong or ended one is 401, and `me/...`
needs one. The first time the account is found by the phone number they proved, but only when it has no email or the team wrote it down.
At the door that number needs no other code.

| Route | What it does |
| --- | --- |
| `GET ` (the shop itself), `logo`, `images/:id`, `pages/:slug` | Name, contact, menu and rules of the shop; only photos shoppers may see; its own texts. |
| `GET texts/:locale` | The texts of the page in one of its languages (`languages` of the shop itself). |
| `GET deals` | The sections and tabs of the deals page: `{ off, count }`, at least so many percent off; 0 for all. `GET products?sale=20` lists one. |
| `GET home`, `GET products`, `GET suggest?q=` | Sections of the first page, or its usual rows; products by category, collection, brand, type, filters, price, sale, stock and search, with counts and an order, or by `slugs`; suggestions. |
| `GET products/:slug`, `GET products/:slug/reviews` | A product with its variants, related products and the facts of schema.org; its reviews and stars. |
| `POST delivery`, `POST cart` | Does the shop deliver there and for how much; the sums of a cart with a coupon, and what is missing for free delivery. `points: true` pays with the points of whoever is signed in, as far as the shop allows it; `pointsMost` says how many that are. `POST orders` takes the same. |
| `GET videos/{file}` | The uploaded video of a product on sale (its Video file field, up to 25 MB), in the parts a player asks for. |
| `POST orders` | Places an order with the browser's own random `key`, paid online, on delivery or afterwards. `pay: true` in the answer: it waits for its online payment. |
| `POST orders/pay`, `orders/pay/state`, `orders/pay/stop` | Opens the page to pay an own order on; how the payment stands (`back: true` asks the gateway first); does not pay, which cancels the order. All take `{ proof }`. |
| `POST phone`, `phone/state` | `{ key, phone }` sends a code; `{ key, id }` says whether it was typed in, and on which page. |
| `POST orders/find`, `cancel`, `return`, `review` | A shopper's own order. |
| `POST orders/invoice`, `photo` | Its invoice; `{ proof, photo }` keeps a photo (base64, at most about 180 KB) whose `id` goes in `photos` of a return. |
| `POST questions` | The contact page: `{ name, email, phone, topic, orderNumber, message }`. The order is linked only when the email is the one it was placed with. Support opens a ticket from `ecomm.questions.created`. |
| `POST newsletter` | The sign-up at the foot of the page: `{ email }`. Website adds it to its subscribers from `ecomm.newsletter-signups.created`. |
| `POST alerts` | Asks for one email when a variant is back. |
| `GET account` | Who is signed in: details, addresses, points, store credit and the code for friends; `{ account: null }` for a guest. |
| `POST account/code`, `verify`, `sign-out` | Sends a code to an email; opens the session with it, and sets a new `password` if one is sent; ends this session or all of them. |
| `POST account/password` | `{ email, password }` opens the session with a password. |
| `POST account/profile`, `addresses`, `addresses/delete` | Changes what the account keeps. |
| `GET account/orders`, `returns`, `credit` | Only the shopper's own, by page. |
| `GET account/bag`, `POST account/bag` | The cart and saved products of the account; `{ saved, cart, join }` takes their place, or joins them. |
| `GET account/subscriptions`, `POST account/subscriptions`, `subscriptions/change` | The shopper's own; a new one; change, pause, skip or cancel. |
| `POST account/redeem` | A gift card becomes store credit. |
| `GET gift-cards`, `POST gift-cards` | Amounts and designs; orders a card. |
| `POST gift-cards/pay`, `gift-cards/pay/state` | `{ key }` of the purchase: opens the page to pay it on; how the payment stands. |
| `GET me/screens/{home\|products\|products/{category}\|product/{slug}\|cart\|checkout\|checkout/{rate}\|addresses\|orders\|orders/{page}\|order/{number}\|again/{number}\|returns\|returns/{page}\|return/{number}\|saved}` | The screens of the shop's phone app as server-driven UI; their buttons call the routes above. The profile screen comes from the Customers portal. |
| `GET me/products` | The app's list of products: `q`, `category`, `sort`, `page`, `pageSize`. |
| `POST me/cart` | One step of the app's cart: `{ add: { variant } }`, `{ set: { variant, quantity } }`, `{ coupon: { code } }`, `{ points: { on } }` (pay with points), `{ join: { lines: [{ variant, quantity }] } }`, `{ empty: {} }`; `{ save: { product } }` and `{ drop: { product } }` keep a product for later or let it go. |
| `POST me/again` | `{ order }` puts what can still be bought of an own order in the cart. `route` in the answer: the cart, or the screen that says what is missing. |
| `GET me/orders/:number/invoice.pdf` | The invoice of an own order as a file. It prints Western letters only; another text is a 422 that says so. |
| `POST me/orders/:number/photo` | A photo for a return of an own order (multipart, part `file`). The answer, or its `id`, goes in `photos` of the return. |
| `GET sellers/:slug` | A seller's page: name, logo, about, website, since, stars and products. |
| `POST cart/keep`, `cart/restore`, `cart/stop` | Keeps a cart for a reminder; the two links of the reminder. |

Beside the API: `GET /p/:org/...` (the shop page with its head), `/p/:org/sitemap.xml`, `/p/:org/app.webmanifest` and `/robots.txt`.

## Events

Out: the normal record events `ecomm.<module>.created`, `.updated` and `.deleted` of products, orders, payments,
returns, customers, reviews, loyalty entries, categories, brands, collections, filters, shop pages, notices, shipping rates
and tax rates. `ecomm.orders.*` is how
other portals hear of a sale. `ecomm.questions.created` carries what a shopper asked on the contact page, `ecomm.newsletter-signups.created` who signed up for the newsletter. Stock movements send none; a product sends `updated` when it runs low, runs out or is back.

`ecomm.notices.created` asks the Communications portal to send an email (`email`, `subject`, `body`, `kind`). Until
Communications can send email, notices stay `queued` and nobody gets one, also no sign-in code and no gift card. The text of a code or a
gift card is never kept here, only in the event.

`ecomm.shipping-requests.created` asks Integrations for a courier (`kind`: rates, book, book-return, label, track, cancel, retry, return; and `pickup` to register the address of a warehouse), see "Parcels" in its README.

`ecomm.payment-requests.created` asks Integrations for a page to pay on, its end, or a refund (`kind`: checkout, checkout-end, refund), see "Payments" in its README.
`ecomm.otp-requests.created` asks Communications for a code to a phone number.

In: `integrations.checkouts.updated`, `integrations.payments.updated` and `integrations.refunds.updated` say how a page, a payment and a refund stand; `communications.otp-logs.created` and
`.updated` whether a code was sent and typed in. `integrations.shipping-answers.created` answers the courier's questions, and `integrations.shipments.created` and `.updated` are news of a parcel;
they may come twice, late or in another order. `integrations.slots.created` and `.updated` and `integrations.alerts.created` say how the courier connection stands.

`marketing.coupons.created`, `.updated` and `.deleted` keep the copy of the coupons; `communications.messages.updated`
marks a notice as sent or failed and drops the text of a sent one.

On a schedule: open online payments every minute; back-in-stock emails, gift cards whose day has come and reminders of carts and subscriptions every 15 minutes; orders of the shop
page that nobody paid and store credit that ended every hour.

Removals whose notice is over are done every 15 minutes (`ecomm.removals`). Sellers get emails (notice kind `seller`) when their application or a request is decided, and the shop's desk gets one when something waits for it.

Sign-in codes, gift cards and reminders are notices too. They are sent even when the shop does not email about orders.

## MCP tools

Staff: `get_shop_dashboard`, `get_product`, `save_product`, `set_product_status`, `duplicate_product`,
`suggest_product_texts`, `list_stock`, `adjust_stock`, `get_shop_settings`, `quote_order`, `place_order`, `get_order`,
`change_order`, `change_order_contact`, `record_payment`, `set_order_status`, `add_order_note`, `cancel_order` (confirm),
`list_online_payments`, `get_online_payment`, `check_online_payment`, `ask_parcel_prices`, `book_parcel` (confirm), `get_parcel_label`, `track_parcel`, `cancel_parcel` (confirm),
`open_return`, `get_return`, `set_return_status`, `get_customer`, `save_customer`, `get_loyalty_overview`, `add_review`,
`moderate_review`, `change_products`, `import_parcels`, `get_collection`, `preview_collection`, `save_collection`,
`delete_collection` (confirm), `send_stock_alerts`, `list_store_credit`, `list_gift_cards`, `list_gift_card_orders`, `get_gift_card_order`, `resend_gift_card_order` (confirm), `ask_gift_parcel_prices`, `book_gift_parcel` (confirm), `follow_gift_parcel`, `cancel_gift_parcel` (confirm), `get_gift_card`,
`record_gift_card_payment` (confirm), `get_referral_report`, `list_carts`, `send_cart_reminder` (confirm),
`list_delivery_postcodes`, `list_subscriptions`, `get_subscription`, `change_subscription`, `list_warehouses`,
`ask_return_pickup_prices`, `book_return_pickup` (confirm), `get_return_pickup_label`, `track_return_pickup`, `cancel_return_pickup` (confirm),
`get_page_sections`, `list_shop_links`, `get_shop_menus`, `write_shop_page`.

Owners and admins: `delete_product`, `save_shop_settings`, `refund_order`, `refund_return`, `retry_online_refund`, `delete_customer`,
`adjust_points`, `delete_review`, `adjust_store_credit`, `issue_gift_cards`, `resend_gift_card`, `cancel_gift_card`,
`delete_test_orders`, `delete_delivery_postcodes`, all with confirm; `save_delivery_postcodes`, `import_delivery_postcodes`,
`suggest_postcodes`, `save_warehouse`, `delete_warehouse` (confirm), `register_warehouse`,
`save_page_sections` (confirm), `save_shop_menus` (confirm); and a refund with `cancel_order` or a `late` return.

Sellers (staff may read; the writes need an owner, an admin or a store manager and are all confirmed): `list_sellers`, `get_seller`, `list_seller_orders`, `list_product_requests`, `get_product_request`, `list_seller_places`, `list_seller_removals`, `get_seller_removal`, `list_commission_offers`, `get_seller_rules`, `list_seller_payouts`, `get_seller_payout`, `get_seller_owed`, `get_seller_bank`; `add_seller`, `check_seller_bank`, `create_seller_payout`, `set_seller_payout_status`, `review_seller`, `change_seller`, `answer_seller_connection`, `set_seller_rules`, `review_product_request`, `review_seller_place`, `start_seller_removal` (the reason is `why`), `review_seller_removal`, `cancel_seller_removal`, `save_commission_offer`, `delete_commission_offer`, `set_store_manager`; owners and admins read `list_store_managers`.

The engine's record tools read every list and write categories, brands, filters, shop pages, gift card designs, occasions and rates.

## Not here yet

Cards that are charged by themselves for a subscription, stock per warehouse (a product lies in one), signing in with a phone or Google, an own domain (the web server in front has to pass its visitors to this portal first), invoices
made on the server (they print from the browser), the amount in a courier's wallet that is not low. Sellers: no photos or papers as files (a paper is named and numbered, the shop looks at it elsewhere), what a courier costs is not taken off a seller's payout, a removal never cancels or refunds orders (it waits for them), a seller's own courier is only a name and a tracking address, a bank account check needs Integrations to do `bank.verify` (it does not yet, so the account stays not checked with its reason), stock of a requested change is not changed (stock moves under Stock), and a product has one seller. Marketing
does not hear how often a coupon was used here.

## Tests

- Rust (`server/src/tests/`, with `TEST_MONGODB_URI`): every route and rule, two orders for the last piece or the last use
  of a coupon, one subscription on two servers, one parcel booked twice, two carts that join at once, two checkouts with the same store credit, online payments that are forged, repeated, late or of the wrong amount, refunds that fail, wrong codes, photos and returns of somebody else, what strangers may see and do on the shop page, other organizations, members and owners, the MCP tools.
- Sellers: a plain member becomes a seller and sees only the seller pages; the application and its terms; requests; pause and bring back; places and postal codes at the checkout; orders, shipping and the dashboard; offers; removals with notice and open orders; an own courier; store managers; the MCP tools.
- Web: every page and dialog and the whole shop page, 100% covered.
