# The business portals and their phone apps

For a developer who is new. It explains how Salon, Customers, Dine, Fleet, Inventory and Mobile Apps work together, and how
the phone apps fit in. Each portal's own rules and routes are in `portals/<id>/README.md`; every event is in
[events.md](events.md); the icons are in [icons.html](icons.html).

## The three rules

1. **A portal keeps its own data.** It has its own server, database and queue. It never reads another portal's database and
   never calls another portal.
2. **Portals talk through events.** `<portal>.<module>.<created|updated|deleted|restored>` goes out over RabbitMQ in the same
   step as the change. Only the owner may send it. The engine skips an event it handled already.
3. **Every capability has one owner.** `catalog/capabilities.json` names it, and `scripts/check-portals.mjs` fails when a second
   portal has a module of the same id without being listed there.

A portal hears an event in one of two ways: a `reactions` entry in `portal.json` (data only: copy these fields into that
module), or `fn bindings()` and `fn on_event()` of its extension in `server/src/main.rs`, when there is something to work out.

## Who owns what

| Portal | Owns | Takes from others |
| --- | --- | --- |
| **Salon** | Branches, services, staff levels, the diary (`appointments`, `visits`), bills, packages, memberships, `commissions` | Online bookings from Bookings |
| **Customers** | One record per phone number, their timeline (`activity`), `points`, `vouchers`, `segments`, `feedback`, app `sign-ins` | Orders, sales, visits, bookings, deliveries and tickets of the others |
| **Dine** | Restaurants, tables and their QR codes, menu, `recipes`, `orders`, kitchen `tickets`, `reservations` | Riders from Fleet, items from Inventory, online payments |
| **Fleet** | `riders`, `zones`, fees, `jobs` with `stops`, offers, earnings, `settlements` | Dine's deliveries, requests of outside apps |
| **Inventory** | `items`, `stock-levels`, `moves`, `counts`, `suppliers`, `purchase-orders` | What Dine's kitchen used |
| **Mobile Apps** | The phone apps of a business (`apps`), their `builds`, store `releases` and `devices` | Answers of GitHub through Integrations |

Three portals work for all of them. **Finance** books money and pays people, **Communications** sends messages, and
**Integrations** holds the payment gateway and all provider keys. A vertical writes a `notices` record and Communications sends
it; `communications.messages.updated` brings back whether it was sent.

## How they are connected

```mermaid
flowchart LR
  Guest([Guest's phone]) -->|QR page or app| Dine
  Outside([Outside app]) -->|POST /api/v1/incoming-events| Developers
  Bookings -->|bookings.bookings.*| Salon
  Salon -->|salon.visits.*| Bookings
  Developers -->|developers.incoming-events.created| Fleet
  Dine -->|dine.orders.*, dine.branches.*| Fleet
  Fleet -->|fleet.jobs.*| Dine
  Dine -->|dine.usage.created| Inventory
  Inventory -->|inventory.items.*| Dine
  Dine -->|dine.payment-requests.created| Integrations
  Integrations -->|integrations.checkouts.updated, payments.updated| Dine
  Dine & Salon & Fleet -->|orders, appointments, jobs| Customers
  Customers -->|customers.sign-ins.*| Dine
  Dine -->|dine.payments.created| Finance
  Salon -->|salon.payments.created, salon.commissions.updated| Finance
  Fleet -->|fleet.settlements.created| Finance
  Inventory -->|inventory.purchase-orders.updated| Finance
  Fleet -->|webhooks for fleet.jobs.*| Developers
  Developers -->|signed POST| Outside
```

## Customer sign-in

The Customers portal signs customers in for the apps of an organization (Ecomm keeps accounts of its own).

1. The app sends the phone number to `POST /api/public/customers/{org}/code`; a six-digit code goes out as a notice. It is good for
   ten minutes and five tries, and at most five are sent in an hour.
2. `POST …/verify` answers a random session key. The portal keeps only its fingerprint, in `sign-ins`.
3. `customers.sign-ins.created` and `.updated` tell the other portals. One whose extension says `fn customers() -> bool { true }`
   remembers them (`engine/src/customer.rs`).
4. The app sends the key as `x-customer-session`; `customer::signed_in()` answers who it is, without asking another portal.

5. In the food app of many businesses (kind `food`, built for none) `POST …/hop` gives a guest a session at the next business on the
   word of the one before, but only where they are new: what a business has of a customer takes a code of its own.

The team, riders and employees sign in with their DashApp account instead.

## Screens the server sends

A phone app has almost no pages of its own. A portal's server answers a page as JSON (title, components, actions), built and
checked with `sdui/rust`; `sdui/kotlin` draws it in the app and `sdui/web` in a browser. A component an app does not know is
left out, so old versions keep working. The format is in [sdui/README.md](../sdui/README.md).

What an app expects of its portal ([mobile/README.md](../mobile/README.md)):

| Who | Route | Sign-in |
| --- | --- | --- |
| Team, rider, employee | `GET /api/o/{org}/{segment}/screens/{route}` | `Authorization: Bearer` |
| Customer | `GET /api/public/{segment}/{org}/me/screens/{route}` | `x-customer-session` |

Every app opens `home`; its other tabs are in `Kind` (`Config.kt`) and are routes too. To see which portals have screens already:
`grep -rl screens/ portals/*/server/src`. A new kind of app needs an entry in `Kind`, its screens in the portal, and the kind in
the Mobile Apps portal.

## Apps under a business's own name

One code base (`mobile/`) makes every app. The Mobile Apps portal keeps the name, icon, colour, store ids, organization and kind.

1. An owner or admin asks for a build. The portal starts `.github/workflows/mobile-app.yml` through Integrations' GitHub connection
   (`mobile.connection-requests.created`), with a key for that piece of work alone.
2. The workflow fetches the values and the icon, makes the Android or iPhone app, and hands the files back.
3. A release goes to testers at once, and to everyone only after an owner or admin says yes.
4. When it starts, the app says `hello` with its version, and hears whether it may or must update.

Server settings and store keys: [portals/mobile/README.md](../portals/mobile/README.md) and the head of the workflow.

## Flow 1: an order from a table's QR code

1. The guest opens `/t/{org}/{code}`, the page of that table, and orders without signing in. Dine works out the price from its
   menu. The order is `placed` until the team accepts it, or `accepted` at once when the rules say so.
2. Accepting makes one kitchen ticket per station. When a ticket is ready, the recipes tell what it used: one `usage` record per
   ingredient, once per ticket. Inventory hears `dine.usage.created` and takes the item off the main store.
3. The guest pays at the table with the team, or online: Dine asks with `dine.payment-requests.created`, Integrations answers with
   the page (`integrations.checkouts.updated`), then the money (`integrations.payments.updated`).
4. Finance books `dine.payments.created`. A served order with nothing due becomes `completed` and the table is left.
5. Customers follows `dine.orders.*`. With a phone or email on the order it is on that customer's timeline; once completed it counts
   as spent and earns points, if Dine is among the portals that earn.

## Flow 2: a food delivery with proof

1. An order of kind `delivery` that is accepted (`dine.orders.updated`) becomes one Fleet job: pickup at the restaurant (known from
   `dine.branches.*`), drop at the guest, and the cash to collect.
2. Every ten seconds a round offers waiting jobs to the nearest rider on duty who fits. No answer or no: the next one.
3. The rider picks up and the order turns `out` (`fleet.jobs.updated`). The guest can follow the rider on the tracking page.
4. At the door the rider gives proof, as the rules say: the customer's code (the usual), a photo, a signature or nothing.
5. `fleet.jobs.updated` with `delivered` makes Dine book the cash and complete the order. If money is still due, it stays open.
6. Settling with a rider makes `fleet.settlements.created`, and Finance a payout.

From the food app of many businesses (`GET /api/public/dine-market`) the guest pays the restaurant as always. The order keeps
DashApp's percent of that moment, and its `commission` once completed; Dine shows both sides a statement per month.

## Flow 3: a salon booking to bill and commission

1. The desk books in the diary, or a customer books in Bookings. A confirmed booking (`bookings.bookings.*`) of a service with the
   same name as one of the salon's becomes an appointment, with the person whose email matches.
2. Salon's own appointments go the other way: `salon.visits.*` blocks those hours on that person's booking page.
3. The bill finishes the visit. A package or the best membership comes off first, then a discount, then tips are shared. Each service
   gets its commission from what it really brought.
4. Finance books `salon.payments.created`. Customers follows `salon.appointments.*` for the timeline and points.
5. An owner or admin approves the commission sheet of a period (`salon.commissions.updated`). Finance makes a payout; when that is
   paid, `finance.payouts.updated` marks the sheet paid.

## Flow 4: an outside app asks for a delivery

1. With an API key it sends `POST /api/v1/incoming-events` to Developers: type `delivery.requested`, a `reference` of its own, and in
   `data` the same body as Fleet's `POST jobs`. The same reference again changes nothing.
2. Fleet hears `developers.incoming-events.created` and makes the job. When something is wrong it makes a `failed` job that says why.
3. A webhook on `fleet.jobs.created` and `fleet.jobs.updated` tells the outside app the rest. `delivery.cancelled` with the same
   reference cancels, until the rider has the goods.

## When you change something

- A new event or a new listener: run `node scripts/events.mjs`. A new icon or portal: `node scripts/icons.mjs`.
- `node scripts/check-portals.mjs` checks definitions, owners, events and both generated files; CI runs it.
- Need data another portal owns? Hear its events and keep only the fields you use. Do not make a second module for it.
