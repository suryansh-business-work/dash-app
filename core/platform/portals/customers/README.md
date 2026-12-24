# Customers portal

`customers.dashapp.cloud`: one record of each customer, whichever portals they use. A phone number is one customer. Their
orders, visits, bookings and enquiries arrive by themselves; points, rewards, segments and feedback live here; and the
sign-in of every customer app (salon, food, laundry, shop) is this portal's.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `customers` | API | Who they are, tags and consent. What is counted (visits, spent, points, rating, first and last seen) is this portal's alone |
| `rewards`, `segments` | API | What points buy; rules that group customers |
| `activity`, `points`, `vouchers`, `feedback`, `sign-ins`, `notices` | extension | Only this portal's routes and events change them |

## Rules

- **One phone, one customer** (`server/src/people.rs`). A phone is told by its last ten digits. Someone known only by email
  is found by it until they give a phone. Two records of one person can be joined; a customer who asked for no offers on
  either gets none.
- **Timeline** (`hear.rs`). A sale or visit counts towards visits and spent only while it stands: cancelled is taken off.
- **Points** (`points.rs`). Earned in the portals the organization chose, one per `spendPerPoint`. A sale that is taken back
  takes its points back. Points that end first are used first. The shop and the laundry keep points of their own.
- **Vouchers**. A reward costs points at once and gives a code; a cancelled voucher gives them back.
- **Segments** (`segments.rs`). Every rule that is filled in must fit. A message goes to at most 1000 customers, and only to
  those who get offers.
- Every hour: points and vouchers that ended, birthdays, and how many customers each segment has.

## Team API (`/api/o/{org}/customers/…`, DashApp sign-in)

| Route | Who |
| --- | --- |
| `GET/PUT settings` | read: members; save: owners, admins |
| `GET people/{id}` · `POST people/{id}/notes` `{text}` · `/rewards` `{reward}` · `/feedback` `{rating, comment, about, portal}` | members |
| `POST people/{id}/points` `{points, reason}` · `/merge` `{from}` | owners, admins |
| `POST sign-ins/{id}/end` | members |
| `POST vouchers/{code}` `{status: used \| cancelled}` | used: members; cancelled: owners, admins |
| `GET segments/{id}` · `POST segments/{id}/message` `{subject, text}` | read: members; message: owners, admins |
| `POST feedback/{id}/answer` `{reply}` (empty: closed without one) | members |

## Customers' API (`/api/public/customers/{org}…`)

`POST code` sends a code to a phone, `POST verify` answers with a session key. The key goes in the header
`x-customer-session` to this portal and to every portal whose server listens to customers (`Extension::customers()`,
`engine/src/customer.rs`): they learn of sign-ins from the event `customers.sign-ins.*`, never from this database.
`GET/PUT me`, `POST me/rewards/{id}`, `POST me/feedback` and `POST me/logout` are the customer's own page.

`GET me/screens/{route}` (`server/src/screens.rs`) is the "Profile" tab of every customer app, whichever portal the app is
for: `profile` (points, vouchers, rewards), `profile/edit`, `profile/feedback` and `profile/history`.

## MCP tools

The `customers_*` tools in `server/src/tools.rs` do what the API does, with the same rights, plus the engine's record tools.

## Tests

`cargo test -p portal-customers` (needs MongoDB: `TEST_MONGODB_URI`); `node scripts/coverage.mjs customers` from
`core/platform` (web pages, 100 %).
