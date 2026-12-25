# Laundry portal

`laundry.dashapp.cloud`: laundry, ironing and dry cleaning for businesses with one or many branches. Counter orders
priced per piece, per kg or by fabric; every piece tagged (QR code and text) and followed through each production
stage; quality checks, damage and missing-piece claims; machine loads within capacity, planned maintenance and
consumables taken from stock; piece wages; pickups and deliveries with riders and optimised routes; monthly packages
with quotas; transfers between stores and plants; tracking for customers.

Three phone apps render the server's SDUI screens: the **customer app**, the **worker app** and the **rider app**
(`app/`, Kotlin Multiplatform, Android and iOS).

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `branches`, `fabrics`, `garments`, `services`, `rates` | API | Setup: branch code (on tags), fabric care and price factor, garment catalogue, services with pricing mode, stages and turnaround, per-garment rates (optionally per branch) |
| `customers`, `plans`, `staff`, `machines`, `maintenance`, `consumables` | API | Customers with address and map point; package plans; workers and riders; machines with capacity and service interval; maintenance jobs; consumables with stock, reorder level and use per kg or per piece |
| `orders`, `items`, `batches`, `issues`, `trips`, `transfers`, `subscriptions`, `wages`, `notices` | extension | Only this portal's routes change them |

Option lists each organization edits: `garment-categories`, `service-codes` (codes of services, used by packages
and consumables).

## Rules

- **Pricing** (`server/src/price.rs`). Per piece: the rate of the garment at this branch, else at every branch, else the
  service's base price. By fabric: the same times the fabric's factor. Per kg: base × weight, at least the service's
  least kg. Express adds the service's percentage and uses its express hours. A customer's active package pays for
  pieces (or kilos) of the services it names until its quota is used; pieces over it cost the package's extra price.
  Discounts need an owner or admin.
- **Production flow** (`flow.rs`). A piece's path is `received`, its service's stages in the order sorting, stain,
  washing, dry-cleaning, drying, ironing, then `quality`, `packing`, `ready`. A scan `done` moves it one stage on (a
  scan naming the wrong stage is refused); `rework` sends it back from quality/packing/ready and it returns to quality;
  `hold`, `missing`, `resume`. Every move is logged in `_laundry_scans` (the piece's history, tracking and wages).
  The order's status follows its pieces: received, processing, ready, out, delivered.
- **Batches** (`plant.rs`). A load puts pieces of one stage into one ready machine of the right kind at the same
  branch, within its capacity in kg. Ending it moves the pieces on, counts a machine cycle (every `serviceEvery`
  cycles a planned service job is added) and takes consumables from stock (per kg for loads, per piece for packs).
  Stock at or under its reorder level mails the alert address. A machine reported down gets a repair job.
- **Quality** (`quality.rs`). A report on a tag: missing pieces are marked missing; what quality can fix goes back for
  re-work; serious damage holds the piece as a customer claim. The responsible worker is whoever last finished a
  processing stage. Settling (owners and admins) records compensation and a wage deduction; a found piece resumes.
- **Wages** (`wages.rs`). Pieces finished per stage × the organization's rate (express × factor), plus each rider's
  stops × stop rate, minus the re-work penalty and settled deductions. Owners and admins run a period (drafts) and
  approve (not their own); approved sheets reach Finance as payouts.
- **Trips** (`trips.rs`). Planning a branch's day takes booked pickups and ready home deliveries of that day, shares
  them among riders on duty by direction from the branch, and orders each rider's round by nearest neighbour then
  2-opt. Setting off sends deliveries out; a stop done picks up (order `picked-up`) or delivers (with money collected);
  a failed delivery goes back to ready.
- **Transfers** (`transfers.rs`). Send counts tags out (stage `transfer`); receive counts them in at the other branch
  where they resume; tags not received become missing-piece issues.
- **Packages** (`subs.rs`). A month from the start day; an hourly round ends packages, renews those that renew
  (carrying unused pieces when the plan says so) and warns customers once at 20 % left. A next month already paid in
  the app takes the place of the one that would renew.

## Team API (`/api/o/{org}/laundry/…`, DashApp sign-in)

| Route | Who | |
| --- | --- | --- |
| `GET/PUT settings` | read: members; save: owners, admins | Stage piece rates, express factor, stop rate, re-work penalty, points per 100, alert email, customer messages, tracking address |
| `POST quote` | members | `Intake` → `{ pieces[{garmentName, serviceName, fabricName, price, covered, weightKg}], subtotal, quotaValue, discount, total, hours, weightKg, package }` |
| `POST orders` | members (discount: owners, admins) | `Intake { customer \| newCustomer{name,phone,email,address,lat,lng}, branch, order?, items[{garment, service, fabric?, qty, weightKg?, color, brand, remarks[]}], express, discount, paid, method, deliveryAt, usePackage, notes }` → `{ order, items }` |
| `GET orders/{id}`, `PUT orders/{id}` | members | Order with items (refs filled) and payments; edit notes, deliveryAt, address, lat, lng, express |
| `POST orders/{id}/pay` `{amount, method}` · `/handover` `{unpaidOk}` · `/cancel` `{reason}` | members (unpaid handover: owners, admins) | |
| `POST pickups` `{customer, branch, pickupAt, address, lat, lng, notes}` | members | Booked order without pieces; `pickupAt` is RFC 3339 or a plain `2026-12-23 09:30` in the organization's time zone (Admin's settings) |
| `GET tag/{tag}` | members | `{ item, history, issues }` |
| `GET items/{id}/history` | members | Scan log, newest first |
| `POST scan` `{tag, act: done\|rework\|hold\|resume\|missing, stage?, note?}` | members | `{ item, from, to, order }` |
| `GET queue/{stage}?branch=` | members | Pieces waiting at a stage (express first) |
| `POST batches` `{kind: load\|pack, stage, machine?, tags[], program?}` · `POST batches/{id}/finish` | members | |
| `POST machines/{id}/status` `{status: ready\|down\|service, note}` | members | |
| `GET load?branch=` | members | `{ stages[{stage,pieces,kg,express}], machines[{stage,pieces,kg,machines,working,hours}], overdue[], dueByTomorrow, dailyCapacity, overCapacity }` |
| `POST consumables/{id}/stock` `{kind: in\|out\|count, qty, note}` | members (count: owners, admins) | |
| `POST issues` `{tag, kind, severity, notes}` · `POST issues/{id}/settle` `{status, compensation, deduction, notes}` | report: members; settle: owners, admins | |
| `POST trips/plan` `{branch, date, riders[]}` | members | `{ trips[], unplaced[] }` |
| `GET trips/{id}` · `POST trips/{id}/start` · `/cancel` · `POST trips/{id}/stops/{stop}` `{status: done\|failed, collected, method, note, lat, lng}` | the trip's rider, owners, admins | |
| `POST duty` `{on, lat?, lng?}` | the worker or rider themselves | |
| `POST transfers` `{from, to, tags[]}` · `GET transfers/{id}` · `POST transfers/{id}/receive` `{tags[]}` | members | |
| `POST subscriptions` `{customer, plan, start?, autoRenew}` · `POST subscriptions/{id}/cancel` | members; cancel: owners, admins | |
| `POST wages/run` `{from, until}` · `POST wages/{id}/approve` | owners, admins | |
| `GET me` | members | `{ staff, earned, boss, trip }` for the apps |
| `POST care` `{garment, fabric?, remarks[], notes}` · `GET brief` | members | AI care advice; AI daily brief with its figures |
| `GET screens/{home\|scan\|trip\|earnings}` | members | SDUI screens of the worker and rider apps |

Generic records API (`/api/o/{org}/records/{module}`…) lists and reads every module and writes the setup ones.

## Customer API (`/api/public/laundry/{org}/…`, no DashApp account)

| Route | |
| --- | --- |
| `GET track/{code}` | One order by its tracking code (in every customer message): steps, pieces with stage, money, branch |
| `GET branches` | Open branches and the organization's name |
| `POST code` `{contact}` | Sends a 6-digit code by WhatsApp (phone) or email; 5 an hour per contact |
| `POST verify` `{contact, code, name?}` | `{ session, until, customer }`; a new phone signs up with `name` |
| `GET me`, `PUT me` | With header `x-customer-session` (signed in at the Customers portal) or `x-laundry-session` (signed in here): customer, latest orders, current package; change name, email, address, landmark, lat, lng, whatsapp, preferences |
| `GET me/orders/{id}`, `POST me/pickups`, `POST me/logout` | |
| `GET paid` | The page a customer sees after paying: go back to the app |
| `POST me/plans/{id}/buy` | Begins to pay a month of a package: `{ purchase, route }`, where `route` is the screen that pays it. The month begins once Integrations says the money came: today, or the day after the package the customer has |
| `POST me/packages/{id}/stop` | The package does not renew by itself any more |
| `GET me/screens/{home\|order/{id}\|pickup\|plans\|plans/pay/{purchase}\|profile}` | SDUI screens of the customer app |

## With other portals (events only)

| Event | Portal | Does |
| --- | --- | --- |
| `laundry.notices.created` | Communications | Sends WhatsApp, SMS or email (codes as secrets); `communications.messages.updated` marks them sent or failed here |
| `laundry.orders.created/updated` (received) | Finance | A draft invoice per order, once, not for package-only orders; money taken at the counter stays in this portal's payments |
| `laundry.wages.updated` (approved) | Finance | A payout to the worker; `finance.payouts.updated` paid marks the sheet paid |
| `laundry.payment-requests.created` | Integrations | A page to pay a package on; `integrations.checkouts.updated` and `integrations.payments.updated` say what became of it |
| `laundry.customers.created` | CRM | A contact |
| `hr.employees.created/updated` | here | New people become workers; people who left stop working |

Loyalty points live on the laundry customer (earned on delivery at the rate in settings), not in Ecomm, so a shop's
points are never mixed with a laundry's.

Every event also reaches Logs (audit), Analytics (counts) and Workflows (automations); MCP tools are listed below.

## MCP tools

`laundry_quote`, `laundry_take_in`, `laundry_order`, `laundry_find_orders`, `laundry_pay`, `laundry_tag`,
`laundry_scan`, `laundry_workload`, `laundry_report_issue`, `laundry_settle_issue` (confirm), `laundry_plan_trips`,
`laundry_send_transfer`, `laundry_subscribe`, `laundry_run_wages`, `laundry_approve_wages` (confirm),
`laundry_care_advice`, `laundry_daily_figures`, plus the engine's record tools for every module. Members' AI apps get
every tool but settling claims and working out or approving wages; a discount through `laundry_take_in` needs an owner
or admin, as at the counter.

## Tests

`cargo test -p portal-laundry` (integration tests in `server/src/tests/` need MongoDB: `TEST_MONGODB_URI`);
`node scripts/coverage.mjs laundry` from `core/platform` (web pages, 100 %); the phone apps: [`core/platform/mobile`](../../mobile/README.md).
