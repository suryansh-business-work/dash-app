# Realstate portal

`realstate.dashapp.cloud`: the sales and after-sales desk of a real estate developer, from the first enquiry to the keys,
for flats, villas, plots, shops and offices. It also covers the land, construction, purchases and rentals behind them.
Server in Rust on `portal-engine` (`server/`), pages in React (`web/`). Unit types, configurations, facings, lead sources,
reasons a buyer is lost, banks, property portals and snag areas are option lists that each organization edits under Lists.

## Pages

| Section | What |
| --- | --- |
| Inventory | The stacking plan of a project, tower by tower and floor by floor, coloured by status. A unit can be held for a buyer for some hours, reserved, taken off sale or put back. Units are made in bulk (`A-1203`, `A-003` for the ground floor, `A-B1-02` for a basement) |
| Buyers, Site visits | Leads with budget, configurations, locations, area and facing. A duplicate phone or email is refused, and a channel partner owns a buyer for the days set in the settings |
| Matching | Units that suit a buyer, or buyers that suit a unit, scored 0–100 with the reasons |
| Cost sheets | Base price by the project's area basis, floor rise, location charge (PLC), the price list (area, fixed or percent, at agreement or at possession, optional ones), the plan's discount, GST, stamp duty and registration. A discount above the limit waits for an owner or admin. PDF, send, approve, refuse |
| Bookings | A unit is booked from a cost sheet with the token money. Then allotment, agreement, registration, possession and keys, plus home loan, brokerage, cancellation with forfeit and the refund, an allotment letter, and the history |
| Channel partners | Registration and approval (owners and admins), the percent they earn, and brokerage that falls due once the buyer has paid the project's share |
| Collections, Dues, Receipts | Dues come from the payment plan's stages (on booking, after some days, at a construction stage, at possession). Demand letters, reminders with interest at the project's rate, receipts set against the oldest dues, cheques that clear or bounce, TDS, RERA escrow per project, defaulters and ageing |
| Home loans | Each buyer's bank, application, amount sanctioned, and what the bank has paid out (receipts paid by loan) |
| Handover, Snags | Units that have reached possession, what still blocks the keys (money left, open snags), and who took them |
| Projects, Price list, Payment plans | RERA number and validity, escrow percent, area basis, base rate, floor rise, taxes, forfeit and late-payment rules, towers |
| RERA and approvals | Registrations, quarterly progress reports, annual audits and extensions with their due days |
| Land | Parcels, owners, agreement, price paid, approvals |
| Construction | Milestones and bill-of-quantities (BOQ) lines with contractor, progress and certification. A finished stage triggers its demands |
| Vendors, Purchases, Stock | Orders (above a limit they need an owner), goods received, materials issued to the site, and returns, written as `material \| quantity \| measure \| rate \| GST%` lines. Stock per site follows from them |
| Portal listings, Leases | Listings on 99acres, Magicbricks, Housing.com and the organization's website with the leads each brought; tenants with rent, maintenance, deposit, yearly escalation and lock-in |
| Messages, Settings | Emails sent through Communications; hold hours, holds per buyer, lead ownership days, discount limit, cost sheet validity, days to pay a demand, reminder days, order limit, the letterhead, and the key for portal leads |

## Rules

- **A unit is sold once.** Booking first saves the unit as booked with its version. Of two people booking the same unit,
  only one save succeeds. If anything after that fails, the unit goes back as it was. A held unit can be booked only
  for the buyer it is held for, and a reserved one only by an owner or admin.
- **Money adds up.** Amounts are summed in whole paise. The parts of a payment plan always add up to the price, and a
  receipt is set against the dues in order. Bookings, cost sheets, dues, receipts and messages change only through this
  crate (`writes: "extension"`, or the guard), never through the plain record API.
- **The clock** (`realstate.clock`, every 5 minutes, or *Run now* on Collections) frees holds that ran out, expires cost
  sheets, raises the demands that are due (by days, by finished construction stages), sends reminders and adds interest,
  makes RERA filings due, raises monthly rent and settles purchase orders.
- **Leads from portals**: `POST /api/public/realstate/{org}/leads` with the header `x-realstate-key` (made in Settings, shown once,
  only its hash is kept). Takes `name, phone, email, portal, listing, message, budgetMax, configuration, location`. A buyer
  already known by phone or email gets a note instead of a second record. Limited per address and per organization.
- **Emails** are records of `notices`. Communications sends them (`realstate.notices.created`) and reports back whether they
  were sent or failed.

## The buyer's app

Public routes under `/api/public/realstate/{org}/me`, signed in at the Customers portal (`x-customer-session`). The buyer
is the one with the phone they signed in with; somebody new becomes a buyer with their first visit. What belongs to
another buyer or partner answers 404. Free units are the available ones and those on hold for this buyer, in projects
on show. Prices follow the project's own price list; the only discount shown is that of the payment plan looked at.

| Route | What |
| --- | --- |
| `POST visits` | Asks for a site visit: `{ project, at, pickup }`, with `at` on the organization's clock (`2026-12-27 11:00`), from an hour to 60 days ahead, at most five at once. The team's address in Settings gets an email |
| `GET photos/{id}` | A photo of a project that is on show |
| `POST visits/{id}/cancel` | Calls off a visit that is still to come |
| `GET projects/{id}/units?configuration=&page=&pageSize=` | A page of the free units of a project |
| `GET units/{id}/plans/{file}` | A floor plan (picture or PDF) of a free unit |
| `GET quotes/{id}/quote.pdf` | A cost sheet the sales team sent them (`sent` or `booked`) |
| `POST bookings/{id}/snags` | Reports a snag in their own home: `{ title, area, notes }`, as `severity: minor` and `reportedBy: buyer`. The same open one twice is refused, and so are more than 100 waiting. The team gets an email. Snags of an earlier owner of the unit, notes and vendors are never shown |
| `GET partner/leads?q=&page=&pageSize=` | A channel partner's own buyers |
| `POST partner/leads` | Registers a buyer: `{ name, phone, email, configuration, notes }`. A phone or email that is known already is refused without a word about whose it is |
| `GET dues/{id}/demand.pdf`, `GET receipts/{id}/receipt.pdf`, `GET bookings/{id}/allotment.pdf` | Their own letters and receipts |
| `GET screens/{home\|visits\|visit/{id}\|ask\|ask/{project}\|project/{id}\|booking/{id}\|documents}` | The screens as server-driven UI. The Customers portal serves the profile |
| `GET screens/{units/{project}\|unit/{id}\|unit/{id}/{plan}}` | Free units, and one with its floor plans, cost sheet, and what each stage of a payment plan asks for |
| `GET screens/{snags/{booking}\|snag/{id}\|report/{booking}}` | Snags of their own home |
| `GET screens/{partner\|partner/register\|partner/lead/{id}}` | For somebody whose phone is that of an approved channel partner, reached from `home`; 404 for everybody else. Their buyers with the stage and until when they are theirs, and the brokerage of each sale. Once the days of a registration are over without a sale, only the name and the days are shown |

## MCP

`realstate_inventory`, `match_units_for_buyer`, `match_buyers_for_unit`, `cost_sheet_preview`, `make_cost_sheet`, `unit_lock`,
`book_unit` (asks to confirm), `get_booking`, `booking_step`, `cancel_booking` (asks to confirm; owners and admins),
`record_receipt`, `raise_demand`, `realstate_collections`, `realstate_loans`, `realstate_handover`.

## Running

```sh
cargo run -p portal-realstate                       # API on :9128
npm run dev -w @dashapp/web-realstate               # pages on :10128
cargo test -p portal-realstate                      # needs TEST_MONGODB_URI (a replica set)
node scripts/coverage.mjs realstate                 # web tests, 100% coverage
```
