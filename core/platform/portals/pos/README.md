# Counter POS portal

`pos.dashapp.cloud`: a point of sale for any counter business (shop, cafe, salon, kiosk). Cashiers ring up a cart from
the catalogue, take cash, card, UPI or a split of them, print a receipt, and void or refund with a manager's PIN.
Every register has shifts with opening and closing cash and the variance. The web counter keeps working without a
network: sales wait in the browser and are sent again when it is back.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `items`, `taxes`, `outlets`, `registers`, `staff`, `coupons` | API | Catalogue (SKU, price, tax name, category, active), tax rates (percent, inclusive or not), outlets, registers, coupon codes (percent off, minimum bill, uses, dates, outlet) |
| `shifts`, `sales`, `refunds`, `devices`, `offers`, `settings` | extension | Only this portal's routes change them |

Option lists each organization edits: `payment-types` (cash, card, upi), `taxes` (tax names), `categories`, `units`,
`return-reasons`. Money is in the organization's currency; the server keeps it in minor units.

Other portals reach this one only by events. Active **Ecomm products** and **Marketing coupons** are mirrored into
`items` and `coupons` by reactions in `portal.json`. Every sale emits `pos.sales.created` (and `pos.refunds.created`
for voids and refunds), so Finance and Ecomm can react.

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
- **Offline** (`web/src/queue.ts`, `offline.ts`). The catalogue is cached in the browser; a sale made without network
  is kept in IndexedDB with its client id and sent when the browser is online again. Prices of an offline sale are
  trusted; if the catalogue price changed meanwhile the sale is kept and the bill shows a warning. A discount over the
  limit cannot be made offline.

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

## Device API (`/api/public/pos/{org}/…`, header `x-pos-device`)

A paired tablet or phone has no sign-in. `POST pair {code}` (rate limited) returns its token once; only hashes of the code and the token are stored. With the token it may `GET device/catalog`, `POST device/quote`, `POST device/sales` (its register is forced), `POST device/shifts`, `GET device/shifts/current` and `POST device/shifts/{id}/close`; the same PIN and approval rules apply. A revoked device is refused at once. Devices are written only by the portal (`devices` module is extension-written).

## MCP tools

`pos_catalog`, `pos_price_cart`, `pos_sell` (confirmed), `pos_get_sale`, `pos_void_sale` (confirmed),
`pos_refund_sale` (confirmed), `pos_open_shift`, `pos_close_shift`, `pos_current_shift`, `pos_set_pin` (confirmed),
`pos_pair_device` (confirmed), `pos_revoke_device` (confirmed), `pos_sales_report`, `pos_make_offer`, `pos_counter_offer`, `pos_accept_offer` (confirmed), `pos_decline_offer` (confirmed), `pos_settings`; plus the generic list/create/update tools for the API modules.

## Web (`web/`)

Counter (cart, search, register and shift, pay dialog with split, receipt), Sales (bill view, void and refund
dialogs), Shifts (open, close, history), Staff (people and PINs), Devices (pairing), Report (tables and CSV), Offers (counter-offers and the agreement PDF), Poster (QR of the public order link, printable), Settings, and the generic module pages from the platform shell.
Forms use React Hook Form and Yup with the errors under the field. Tests: `node scripts/coverage.mjs pos` (100 %).
