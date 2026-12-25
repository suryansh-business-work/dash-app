# Counter POS portal

`pos.dashapp.cloud`: a point of sale for any counter business (shop, cafe, salon, kiosk). Cashiers ring up a cart from
the catalogue, take cash, card, UPI or a split of them, print a receipt, and void or refund with a manager's PIN.
Every register has shifts with opening and closing cash and the variance. The web counter keeps working without a
network: sales wait in the browser and are sent again when it is back.

**Table service** is an optional module for a cafe, restaurant or salon (Settings › Table service): a menu with sizes,
extras, kitchen stations and serving hours; a floor plan of tables and rooms; food orders (dine-in, takeaway,
delivery) sent to a kitchen screen by station; a QR per table where guests order, call the staff, pay online and rate;
bills split by items or merged; a live desk; and checks before a shift opens.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `items`, `taxes`, `outlets`, `registers`, `staff`, `coupons` | API | Catalogue (SKU, price, tax name, category, active), tax rates (percent, inclusive or not), outlets, registers, coupon codes (percent off, minimum bill, uses, dates, outlet, uses per guest `perGuest`, shown on the table page `onQr`). Items carry a `diet` mark and a `soldOut` switch |
| `tables` | API | Tables, rooms or seats: name, area, seats, place on the plan (`x`, `y` in percent), status (free, busy, reserved, cleaning) |
| `shifts`, `sales`, `refunds`, `devices`, `offers`, `settings` | extension | Only this portal's routes change them |
| `holds`, `refund-requests` | extension | Bills put aside at the counter, and refunds waiting for a manager |
| `orders`, `tickets`, `requests`, `sessions`, `notices` | extension | Food orders (lines with size, extras and a note in the record's detail), kitchen tickets, calls and tasks, visits of a table, and notices to guests |

Option lists each organization edits: `payment-types` (cash, card, upi), `taxes` (tax names), `categories`, `units`,
`return-reasons`, `areas`, `stations` (kitchen screens) and `request-kinds` (what a guest may call for; `clear` is the
staff's task). Items also take a description, a photo, `variants` and `modifiers` (one a line, `Large | 40`: the price
it adds), `onMenu`, a `station` and `availableFrom`/`availableTo` (times of the shop's `utcOffset`). Money is in the organization's currency; the server keeps it in minor units.

Other portals reach this one only by events. Active **Ecomm products** and **Marketing coupons** are mirrored into
`items` and `coupons` by reactions in `portal.json`. Every sale emits `pos.sales.created` (and `pos.refunds.created`
for voids and refunds), so Finance and Ecomm can react: Finance records each bill as a payment. Guests hear about their
order through `notices` rows (`pos.notices.created`, WhatsApp for order news, email for offers) that Communications
sends. Paying online writes `pos.payment-requests.created`; Integrations answers with `integrations.checkouts.updated`
(the payment page) and `integrations.payments.updated` (paid, with the amount checked).

## Rules

- **Pricing** (`server/src/pricing.rs`) is done by the server only. A line discount in percent, then a bill discount
  (percent or amount) and a coupon, shared over the lines pro rata; tax per line from the item's tax (inclusive taxes
  are cut out of the price). The web counter shows the same sum (`web/src/cart.ts`) but the server's answer counts.
- **Manager approval** (`staff.rs`). A bill discount over `discountLimit` (a percent, in settings), a void, a refund and
  closing someone else's shift need a manager's PIN: a missing approval answers `428`, a wrong one or a non-manager
  `403`. PINs are 4 to 8 digits, kept only as a salted hash; 5 wrong tries lock that person for 10 minutes. Owners and
  admins set PINs.
- **Shifts** (`shifts.rs`). One open shift per register; opening needs the cashier's PIN. Expected cash is the opening
  cash plus the cash of sales minus cash given back; closing records the counted cash and the variance. Selling needs
  an open shift unless `requireShift` is off.
- **Sales** (`sales.rs`). Payments must be payment types the organization offers; only cash may be more than what is
  left to pay (the change is returned). A client id makes a sale idempotent: the same id returns the same bill.
- **Voids and refunds** (`after.rs`). A void cancels a whole bill (not after a part refund). A refund gives back up to
  what is left, by a payment type; cash needs an open shift on the register. Each makes a `refunds` row.
- **Refund of chosen items**. A refund names lines and quantities, and the server counts their money (discounts and tax
  included); a quantity cannot be given back twice. Without a manager at hand the cashier **asks** (`asks.rs`): the
  request waits in `refund-requests` until a manager approves it with a PIN or declines it with a reason.
- **Refund to the original payment**. What was paid online may go back the same way (`original`): the portal writes
  `pos.payment-requests.created` with kind `refund`, the bill shows it as on its way, and it is final only when
  `integrations.refunds.updated` says so. A refund the gateway could not make is put back on the bill. A bill paid
  online is refunded, never voided.
- **QR at the counter** (`qr.rs`, `counterQr` in settings). A QR for the exact total opens the payment page
  Integrations returned; it lasts 30 minutes. When the money comes the bill (or the order) closes itself. Money
  that comes in just after the QR was taken back still makes the bill; another amount is marked for review and makes none. Integrations has no QR of a
  provider's own, so this is the QR of the page.
- **Held bills** (`holds.rs`). A cart is put aside with a name and taken back once, by any register;
  prices and the coupon are checked again when it is sold.
- **Offline** (`web/src/queue.ts`, `offline.ts`). The catalogue is cached in the browser; a sale made without network
  is kept in IndexedDB with its client id and sent when the browser is online again. Prices of an offline sale are
  trusted; if the catalogue price changed meanwhile the sale is kept and the bill shows a warning. A discount over the
  limit cannot be made offline.
- **Orders** (`orders.rs`). Table service must be on. A dine-in order needs an active table and starts a visit
  (`sessions`); a delivery needs an address. Lines are priced by the server with their size and extras; a line can be
  changed only until it is sent; after that a manager's PIN and a reason take it off, and the line stays on the order as
  void. An open order can move with its tickets to another table in use (`moves.rs`). Sending makes one ticket per station (`kitchen.rs`); when every ticket is ready the
  order is ready. Statuses: placed (a guest's QR order, to accept or decline), open, preparing, ready, served, billed,
  cancelled. Billing sells what is not billed yet as a counter bill (same payment, shift and approval rules); split
  moves quantities of lines to a new order of the table, merge brings another open order in. A guest rates an order
  once (1 to 5) after it is ready.
- **Kitchen** (`kitchen.rs`). Tickets show oldest first with their minutes; a bump moves new, preparing, ready, done; a
  recall takes a ready or done ticket back and its order back to preparing.
- **Paper**. Kitchen tickets and receipts print through the browser at 58 or 80 mm (`paper`), with a test print and
  reprints. Automatic printing of new tickets is switched on per device; `autoReceipt` prints each bill once it is made.
- **Tables and calls** (`service.rs`). Calls from the table are not made twice while open; when a table has nothing
  left to bill it gets a `clear` task, and doing it frees the table and ends the visit. A table's QR is a public link
  (`/s/<token>`, no sign-in); owners and admins can make a new one, which stops the old one.
- **Guests** (`guest.rs`, `notify.rs`, `pay.rs`). The table page shows the menu served now (only with QR ordering
  on), the calls, and the table's orders of the last 6 hours. Items show their diet mark, average rating and whether they are
  sold out (a sold-out item cannot be ordered). A guest may use a coupon marked `onQr`; `perGuest` counts the bills of
  the same phone (last 10 digits), and the phone is not verified. After billing the guest downloads the invoice, which
  names no customer because everybody at the table opens the same page. With `tellGuests` on, accepted, declined, ready, served
  and billed orders with a phone get a WhatsApp notice. With `payOnline` on, the guest pays the unbilled total through
  the gateway; a captured payment of the right amount marks the order paid online, another amount marks it for review.
- **Offers by email** (`offers.rs`). `send` emails the party a one-time link (14 days) where they accept or decline
  without signing in; the link works once.
- **Activity log** (`activity.rs`). Shifts, bills, voids, refunds, held bills, orders moved or cancelled, voided lines, sold-out
  switches, PINs, devices and settings are written down with who and when. Owners and admins read it, by subject and
  person.
- **Opening checks** (`checks.rs`). Before a shift opens: the register is active, a device is paired to it, a printer
  is set, the cash matches `cashFloat`, and the shop's settings are filled. Opening a shift keeps the summary.

## API (`/api/o/{org}/pos/…`, DashApp sign-in)

| Route | Who | |
| --- | --- | --- |
| `GET catalog` | members | Active items, taxes, registers, payment types, rules, currency |
| `GET/PUT settings` | read: members; save: owners, admins | Shop name and address on the receipt, default tax, discount limit, shift required, receipt footer, public order link |
| `GET managers` | members | Managers who can approve |
| `POST staff/{id}/pin` | owners, admins | Set or change a PIN |
| `POST quote` | members | Cart in, priced bill out (no sale) |
| `GET coupon?code=&outlet=` | members | A coupon's rule if it can be used here |
| `POST shifts`, `GET shifts/current?register=`, `GET shifts/{id}`, `POST shifts/{id}/close` | members | Open, read, close |
| `POST devices`, `POST devices/{id}/revoke` | owners, admins | Start pairing (answers a one-time code, shown once, valid 15 minutes) and revoke a device |
| `POST offers`, `POST offers/{id}/counter\|revise\|accept\|decline`, `GET offers/{id}/agreement.pdf` | members | Offers: put a price to somebody, record their counter-offer, revise our price, accept (agrees on their counter-offer if there is one) or decline; an accepted offer prints its agreement as a PDF (engine PDF facility). Answered or expired offers (409) cannot be answered again |
| `GET report?from=&to=&outlet=`, `GET report.csv?...&by=day\|hour\|staff\|item\|payment` | members | Bills, takings, discounts, tax, refunds, voids and visitors for a range of days (voided bills counted apart), with tables by day, hour, cashier, item and payment type; the CSV is one table |
| `POST sales`, `GET sales/{id}`, `POST sales/{id}/void`, `POST sales/{id}/refund` | members (approval where above) | Sell, read, void, refund |
| `POST sales/{id}/refund/ask`, `POST refund-requests/{id}/approve\|decline` | members (approval to answer) | Ask for a refund now, answer it later |
| `GET sales/{id}/bill.pdf` | members | The bill as a PDF |
| `POST qr`, `GET qr/{id}`, `POST qr/{id}/end`, `POST orders/{id}/qr` | members | A payment QR for a cart or an order, its state, and closing it |
| `GET/POST holds`, `POST holds/{id}/resume\|discard` | members | Held bills |
| `POST orders/{id}/move`, `POST orders/{id}/lines/{line}/void` | members (approval for void) | Move an order, take a sent line off |
| `POST items/{id}/sold-out` | members | Mark an item sold out or back |
| `GET tables/qr` | members | The QR links of all tables, for one print |
| `GET activity?about=&who=&before=` | owners, admins | The activity log |
| `GET menu`, `GET floor`, `POST tables/{id}/place|status` | members | The menu with what is served now; tables with orders, calls and money due; move a table, set its status |
| `POST tables/{id}/qr {renew}` | members; `renew`: owners, admins | The table's QR link |
| `POST requests`, `POST requests/{id}/done` | members | A task or call for a table; mark it done |
| `POST orders`, `GET orders/{id}`, `POST orders/{id}/lines`, `lines/{line}`, `note`, `send`, `status`, `accept`, `decline`, `split`, `merge`, `quote`, `bill` | members | Food orders (see Rules) |
| `GET today`, `GET live` | members | Today's orders, takings, kitchen time and rating; the live desk (busy tables, bills by hour, kitchen queue, calls) |
| `GET kitchen?station=`, `POST tickets/{id}/bump|recall` | members | The kitchen board |
| `GET shifts/checks?register=&cash=` | members | Opening checks |
| `POST offers/{id}/send` | members | Email the offer's answer link |

## Device API (`/api/public/pos/{org}/…`, header `x-pos-device`)

A paired tablet or phone has no sign-in. `POST pair {code}` (rate limited) returns its token once; only hashes of the code and the token are stored. With the token it may `GET device/catalog`, `POST device/quote`, `POST device/sales` (its register is forced), `POST device/shifts`, `GET device/shifts/current` and `POST device/shifts/{id}/close`; the same PIN and approval rules apply. A kitchen display (paired with a `station`, or choosing one) may `GET device/kitchen` and `POST device/tickets/{id}/bump|recall`. A revoked device is refused at once.

## Public pages (`/s/<token>`, no sign-in)

`table`: a table's QR page (`GET /api/t/{token}`; `POST` with `action` `order`, `coupon`, `call`, `rate`, `pay` or `invoice`).
`/paid`: where the payment page of a counter QR sends the guest back.
`offer`: an offer's answer page (`POST {answer: accept|decline}`, once). Devices are written only by the portal (`devices` module is extension-written).

## MCP tools

`pos_catalog`, `pos_price_cart`, `pos_sell` (confirmed), `pos_get_sale`, `pos_void_sale` (confirmed),
`pos_refund_sale` (confirmed), `pos_open_shift`, `pos_close_shift`, `pos_current_shift`, `pos_set_pin` (confirmed),
`pos_pair_device` (confirmed), `pos_revoke_device` (confirmed), `pos_sales_report`, `pos_make_offer`, `pos_counter_offer`, `pos_accept_offer` (confirmed), `pos_decline_offer` (confirmed), `pos_settings`, `pos_menu`, `pos_floor`, `pos_set_table`, `pos_open_order`, `pos_get_order`, `pos_add_to_order`, `pos_send_to_kitchen`, `pos_order_status`, `pos_answer_qr_order`, `pos_split_order`, `pos_merge_orders`, `pos_bill_order` (confirmed), `pos_kitchen`, `pos_bump_ticket`, `pos_recall_ticket`, `pos_table_call`, `pos_call_done`, `pos_live_desk`, `pos_opening_checks`, `pos_send_offer` (confirmed), `pos_show_qr` (confirmed), `pos_qr_status`, `pos_hold_bill`, `pos_held_bills`, `pos_resume_bill`, `pos_ask_refund`, `pos_answer_refund` (confirmed), `pos_activity`, `pos_move_order`, `pos_void_item` (confirmed), `pos_sold_out`; plus the generic list/create/update tools for the API modules.

## Web (`web/`)

Counter (cart, search, register and shift, pay dialog with split and payment QR, hold and resume, receipt), Sales (bill
view, void, refund by items or amount), Refund requests, Held bills, Activity log, Shifts (open, close, history), Staff (people and PINs), Devices (pairing), Report (tables and CSV), Offers (counter-offers and the agreement PDF), Poster (QR of the public order link, printable), Settings (with table service), Live desk, Orders (today's
numbers, guests' orders to accept, an order with lines, sizes, extras and notes, send, split, merge, bill), Floor (plan
with drag, status, calls, table QR, all stickers in one print), Kitchen (board by station with timers, bump, recall, printing), Calls and tasks, Menu (photo,
sizes, extras, hours), opening checks on Shifts, `/kitchen` (a paired kitchen display), `/s/<token>` (the guests' table
page and the offer answer page), and the generic module pages from the platform shell.
Forms use React Hook Form and Yup with the errors under the field. Tests: `node scripts/coverage.mjs pos` (100 %).
