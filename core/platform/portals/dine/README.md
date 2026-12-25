# Dine portal

`dine.dashapp.cloud`: restaurants and cafes with one or many places. Guests order from the QR code of a table, in the food
app, or with the team; the kitchen works through tickets; tables are reserved; recipes tell what a dish costs and uses.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `branches`, `tables`, `dishes`, `choices`, `ingredients`, `recipes` | API | The setup. A table's `code` (its QR) is made by the portal and stays with the table until an owner renews it |
| `orders`, `lines`, `tickets`, `payments`, `reservations`, `usage`, `notices` | extension | Only this portal's routes and events change them |

## Rules

- **Orders** (`server/src/orders.rs`): `placed`, `accepted`, `preparing`, `ready`, then `served` or `out`, `completed`; or
  `cancelled`. The team's orders go to the kitchen at once; a guest's wait for a yes unless the rules say otherwise. An order
  is completed only when it is paid. A cancelled one that was paid shows `refund` until an owner gives the money back.
- **Money** is counted by the server from the menu: size and extras, discount spread over the lines, tax on top or inside.
- **Kitchen** (`kitchen.rs`): one ticket for each station of what is new. Dishes without a station need no cooking. What the
  kitchen has begun only owners and admins take off. A ticket that is ready writes what it used (`usage`), once.
- **The DashApp food app** (`market.rs`): one app with the restaurants (`listed`) of many businesses. Guests pay the
  restaurant itself; DashApp earns a commission in percent on orders of guests who signed in with that app
  (`Customer.app` is `food-market`). An order keeps the percent it was made with. Once completed it has the `commission`: on what was
  paid without tax, packing and delivery; less after money is given back, none when cancelled. One percent holds for every
  business, 0 at first; only platform admins change it.
- **Reservations** (`reserve.rs`): the smallest free table that seats everyone, for `tableMinutes`. Reminders every ten minutes.

## Team API (`/api/o/{org}/dine/…`, DashApp sign-in)

| Route | Who |
| --- | --- |
| `GET/PUT settings` | read: members; save: owners, admins |
| `GET/PUT market` `{percent}` | read: members; save: DashApp platform admins |
| `GET market/statement?month=2026-12` · `GET market/totals?month=` (every organization) | owners, admins; totals: platform admins |
| `GET orders?branch=` · `POST orders` · `GET orders/{id}` · `POST quote` | members |
| `POST orders/{id}/{accept, add, take-off, status, pay, move}` | members |
| `POST orders/{id}/{discount, give-back}` | owners, admins |
| `GET kitchen?branch=&station=` · `POST tickets/{id}/{bump, recall}` | members |
| `GET floor?branch=` · `POST tables/{id}` `{set: free, busy, cleaning, answered, renew}` | members; renew: owners, admins |
| `GET menu` · `POST menu/{id}` `{available}` | members |
| `GET free?branch=&day=&guests=` · `POST reservations` · `POST reservations/{id}` `{status}` | members |

## Guests' API (no DashApp sign-in)

| Route | What |
| --- | --- |
| `GET /api/public/dine-market?city=&q=&lat=&lng=` | Restaurants of every organization that chose to be listed in the food app, by name or cuisine: open ones first, then the nearest |
| `GET /api/public/dine/{org}` · `/menu/{branch}?kind=` · `/photo/{id}` · `/free/{branch}` · `POST /quote` | Restaurants, menu, free times, what an order comes to |
| `GET /table/{code}` · `POST /table/{code}/{orders, call}` · `/table/{code}/pay/{order}` | The page of a table's QR (`/t/{org}/{code}` in the web app) |
| `GET/POST /orders` · `GET /orders/{id}` · `POST /orders/{id}/{pay, cancel, rate}` | A signed-in guest (header `x-customer-session`, signed in by the Customers portal) |
| `GET/POST /reservations` · `POST /reservations/{id}/cancel` | A signed-in guest |

## Phone apps

The screens of the two apps are server-driven UI (`core/platform/sdui`), so a change here reaches every phone without a
release. What somebody chooses is kept by the server (`server/src/cart.rs`) for a month after it was last touched.

| App | Screens | Code |
| --- | --- | --- |
| Guests: `GET /api/public/dine/{org}/me/screens/{route}` (header `x-customer-session`) | `home` (the restaurants, or the menu of the only one), `menu/{branch}`, `dish/{branch}/{dish}`, `cart`, `orders`, `order/{id}`, `book`, `find`, `table`, `table/{code}[/{dish}]`; `profile` is the Customers portal's | `server/src/app.rs`, `seek.rs` (find), `seat.rs` (table) |
| Team: `GET /api/o/{org}/dine/screens/{route}` (DashApp sign-in) | `home`, `order/{id}`, `kitchen`, `tables`, `table/{id}`, `take/{table or counter}[/{dish}]`, `cart`, `menu`, `bookings`, `book`, `place` | `server/src/team.rs` |

The buttons of both use `cart/lines`, `cart/lines/{id}` `{quantity}`, `cart/order` and `times?branch=&day=&guests=` next to
their screens; guests also `cart/kind`, `again/{order}` (choose the dishes of an earlier order), `pay/{order}` (answers the address of the
payment page) and `find?q=&diet=`; the team `place` `{branch}` (the restaurant they work in).

At a table a guest photographs its QR code (`POST table-photo`, read by the server and not kept) or writes it (`POST table`),
then orders from `table/{code}`. The cart keeps the code, so a renewed code ends it. A phone's own camera opens the web page.

Orders, the kitchen and the tables load themselves again every 15 to 20 seconds (`Screen::every`).

Dishes and restaurants show their photo (`/photo/{id}`) when they have one; the list the team orders from has none, so
it stays short.

## Events

- Hears `customers.sign-ins.*`; `integrations.checkouts/payments.*` (paid online); `fleet.jobs.*` whose `portal` is `dine`
  and `record` is an order: rider, `picked-up`, `delivered` with the cash `collected`.
- Finance books `dine.payments.created`; Communications sends `dine.notices.created`; Inventory takes `dine.usage.created` off
  the stock; Fleet makes a job from an accepted delivery in `dine.orders.updated`.

MCP tools: `dine_*` (`server/src/tools.rs`), with the same rules.
