# Customers portal

`customers.dashapp.cloud`: one record of each customer, whichever portals they use. A phone number is one customer. Their
orders, visits, bookings and enquiries arrive by themselves; points, rewards, segments and feedback live here; and the
sign-in of every customer app (salon, food, laundry, shop) is this portal's.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `customers` | API | Who they are, tags and consent. What is counted (visits, spent, points, rating, first and last seen) is this portal's alone |
| `rewards`, `segments` | API | What points buy; rules that group customers |
| `activity`, `points`, `vouchers`, `feedback`, `sign-ins`, `notices`, `account-deletions` | extension | Only this portal's routes and events change them |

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

### Inbox

`server/src/inbox.rs`: what the organization told a customer, in every customer app: `inbox` (with categories: orders, visits,
payments, points, offers, help) and `inbox/{id}`; opening a message reads it. The apps show the number of new ones on a bell.

| Route | What |
| --- | --- |
| `GET me/inbox?category&page&pageSize` | The messages of the phone that signed in, newest first |
| `GET me/inbox/count` | `{unread}` |
| `POST me/inbox/read`, `POST me/inbox/{id}/read` | All of them, or one, are read |

It hears the letters of the portals (`<portal>.notices.created` of ecomm, laundry, dine, pos, fleet, salon, bookings and
realstate) and `support.tickets.*`, and keeps what this portal tells people itself. Only the kinds of letters named in
`category` are shown: never a sign-in code, a letter to the team or a gift card's code. A message belongs to a phone, by its
last ten digits. A letter by email waits until the phone of its order, visit or booking is known, and an email never opens
an inbox. The same news by email and on WhatsApp is one message. Links are left out: they open pages for one person.
Messages stay 180 days (`_customers_inbox`), the phone of an order 800 days (`_customers_inbox_refs`); both are private
collections, no records, so no page of the team shows them.

### Delete my account

`server/src/leaving.rs`, reached from `profile`: `profile/delete` says what goes and what stays, `profile/delete/code` takes
the code, and while a wish waits both show the day.

| Route | What |
| --- | --- |
| `POST me/deletion/code` | Sends a code to the phone the customer signed in with. 409 when their record has another number by now |
| `POST me/deletion` `{code, reason}` | Asks: `{state: "waiting", day}`; `day` is null when Tech has not answered within 5 seconds. Asking twice is one wish |
| `POST me/deletion/withdraw` | Keeps the account, until the request is closed. 409 when nothing waits |

This portal only keeps the wish (`account-deletions`: `name`, `customer`, `phone`, `reason`, `status` waiting, kept, refused or
done, `goesOn`). Tech hears `customers.account-deletions.created|updated`, lets it wait the days of its settings, and answers with
`tech.deletion-requests.created|updated`. A wish that is over stays over. When Tech closes the request as deleted, all the customer's
sign-ins end and their inbox goes. Records are not erased by an event: the team deletes the customer here, as in every portal, and Tech's
page lists what is left. An email in the profile is not proven and never part of a wish.

## MCP tools

The `customers_*` tools in `server/src/tools.rs` do what the API does, with the same rights, plus the engine's record tools.

## Tests

`cargo test -p portal-customers` (needs MongoDB: `TEST_MONGODB_URI`); `node scripts/coverage.mjs customers` from
`core/platform` (web pages, 100 %).
