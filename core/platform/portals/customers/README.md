# Customers portal

`customers.dashapp.cloud`: one record of each customer, whichever portals they use. A phone number is one customer. Their
orders, visits, bookings and enquiries arrive by themselves; points, rewards, segments and feedback live here; and the
sign-in of every customer app (salon, food, laundry, shop) is this portal's. Reviews of the business's places, the answers
to them and complaints are here too.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `customers` | API | Who they are, tags and consent. What is counted (visits, spent, points, rating, first and last seen) is this portal's alone |
| `rewards`, `segments` | API | What points buy; rules that group customers |
| `places`, `review-links` | API: owners, admins and members | Shops and restaurants guests review, with their Google page; links and QR codes that ask for a review. The Google connection and the codes are the server's |
| `reviews`, `complaints` | extension | What guests wrote and the answers; what has to be put right, by whom and until when |
| `activity`, `points`, `vouchers`, `referrals`, `feedback`, `sign-ins`, `notices`, `account-deletions` | extension | Only this portal's routes and events change them |

## Rules

- **One phone, one customer** (`server/src/people.rs`). A phone is told by its last ten digits. Someone known only by email
  is found by it until they give a phone. Two records of one person can be joined; a customer who asked for no offers on
  either gets none.
- **Timeline** (`hear.rs`). A sale or visit counts towards visits and spent only while it stands: cancelled is taken off.
- **Points** (`points.rs`). Earned in the portals the organization chose, one per `spendPerPoint`. A sale that is taken back
  takes its points back. Points that end first are used first. The shop and the laundry keep points of their own.
  Their owner is told `remindDays` days before some of them end (7 at first, 0 never), once and in one message.
- **Friends** (`referrals.rs`). Off until an owner turns it on in Rules. A new customer gives a friend's code, once, never
  their own and not after a first order or visit. Both get points when that first one is done, and lose them when it is
  called off. Orders of the shop do not count: it thanks for its own.
- **What we write** (`wishes.rs`). A message goes to the first channel the customer has on (WhatsApp, email, then SMS, which
  is off until they ask for it) and on which they did not switch off its kind. Codes are always sent.
- **Won deals** (`deals.rs`). A deal won in the CRM makes its company a customer (`kind` company), or adds what its record
  lacks. Phone and email come from a small copy of the CRM's contacts. The deal is on the timeline but not counted as
  spent: Finance has the invoice and Legal the contract.
- **Vouchers**. A reward costs points at once and gives a code; a cancelled voucher gives them back.
- **Reviews** (`reviews.rs`, `reviews/`). Written down, brought in from a CSV file (up to 500 rows: name, stars, review, date)
  or read from Google every hour. What they are about and how the guest felt is told by words in them; the AI sorts them
  better, thirty at a time, on a button. An answer goes out only when a person sends it: the AI writes drafts. On a review
  of Google the answer is public there; if Google refuses, the review says why and waits for another try. An answer to any
  other review is only written down.
- **No review gating** (`reviews/links.rs`). The page of a review link shows every guest the same way to Google, whatever
  stars they choose, because Google forbids asking only the happy ones. Few stars only open the private form as well. Keep
  it so. Opens, stars, clicks to Google and private messages are counted per link and day in `_customers_review_counts`.
- **Google** (`reviews/google.rs`). Asked through Integrations (`customers.connection-requests.created`, provider
  `google-business`), which keeps the keys. Google has to allow the Business Profile API for the Google Cloud project first.
- **Complaints** (`reviews/complaints.rs`). A review with few stars (two or less at first, not older than 30 days), a private
  message or what the team heard. The owner of the place, else the one of the rules, is written to when it comes, when it
  becomes theirs and once when it is late. It ends only with a word on what was done. What the guest wrote and how to reach
  them is in no event.
- **Segments** (`segments.rs`). Every rule that is filled in must fit. A message goes to at most 1000 customers, and only to
  those who get offers. Customers who switched off being grouped by what they buy (`tracking`) are in no segment.
- Every hour: points that end soon, points and vouchers that ended, birthdays, and how many customers each segment has.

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
| `GET/PUT reviews/rules` `{lowStars, dueDays, owner, tone}` | read: members; save: owners, admins |
| `GET reviews/figures?place=&months=` · `POST reviews/written` · `/import` `{place, csv}` · `/sort` | members |
| `POST reviews/one/{id}/draft` `{text}` · `/suggest` (the AI's draft) · `/reply` `{text}` · `/close` | members |
| `GET review-links` · `POST places/{id}/read` · `POST complaints` · `POST complaints/{id}` `{status, owner, due, outcome}` | members |
| `GET google/places` · `POST places/{id}/google` `{location}` (empty: let go) | owners, admins |

## Customers' API (`/api/public/customers/{org}…`)

`POST code` sends a code to a phone, `POST verify` answers with a session key. The key goes in the header
`x-customer-session` to this portal and to every portal whose server listens to customers (`Extension::customers()`,
`engine/src/customer.rs`): they learn of sign-ins from the event `customers.sign-ins.*`, never from this database.
`POST hop {from, app, device}`, with the key of a session at the organization `from`, gives a session here without a code, for an
app with many businesses. It is for people who are new here: `from` can read the codes it sends, so its word never opens
what this business has of a customer already (422 on `code`), and such a session (`hopped`) ends once somebody signs in to
the same customer with a code.
`GET/PUT me`, `POST me/rewards/{id}`, `POST me/feedback` and `POST me/logout` are the customer's own page.

`POST code` and `POST verify` take `email` in place of `phone` for a customer who confirmed that email while signed in with
their phone; anybody else is asked to use the phone (422 on `email`). `verify` also takes `referral`, a friend's code.

| Route under `me` | What |
| --- | --- |
| `POST devices/{id}/end`, `POST devices/end-others` | Ends their other sign-ins |
| `POST contact/code` `{contact}` · `POST contact` `{contact, code}` | Another phone number, or a confirmed email, by a code sent to it. Refused when another customer has it |
| `POST new-photo` (part `file`, 5 MB) · `GET`, `DELETE photo` | Their photo |
| `POST friends` `{code}` | The friend who sent them |
| `GET copy/my-data.json`, `copy/my-data.pdf` | All their data here, without the team's own notes |

`GET me/screens/{route}` (`server/src/screens.rs`) is the "Profile" tab of every customer app, whichever portal the app is
for: `profile` (points, vouchers, rewards), `profile/edit`, `profile/feedback`, `profile/history`, `profile/messages`,
`profile/devices`, `profile/phone`, `profile/email`, `profile/photo`, `profile/friends` and `profile/privacy`.

## The page of a review link

`customers.dashapp.cloud/r/{org}/{code}` (`web/src/ReviewPage.tsx`) opens without sign-in. It uses
`GET /api/public/customers/{org}/reviews/{code}`, `POST …/count` `{what: scans | stars | google}` and `POST …/private`
`{stars, text, name, contact}`. A link that is not in use answers 404.

`GET me/visitor` answers `{visitor}` (`server/src/visitor.rs`): who the customer is to Marketing's pop-ups, the same text on all their
phones, so a pop-up closed on one stays closed on the others. It is a fingerprint; Marketing learns no id, phone or name.

`GET/PUT me/language` `{language}` (`server/src/language.rs`): `en`, `hi` or empty, the language the customer chose in an app. It is
the field `language` of the customer, so another phone of theirs starts with it. The letters of this portal are in English still.

### Phones that take a push

`server/src/phones.rs`. After the sign-in an app hands over the token Apple or Google gave its phone. A token belongs to that sign-in
and to one person at a time. It goes when the sign-in ends, whoever ended it (sign-out, the team, the end of the account), when the
phone gets another one, and after 90 days without a word. It is no record (`_customers_phones`): no page, event or change log
has it. Nothing sends a push yet, and the apps hand over no token yet ([`mobile`](../../mobile/README.md)).

| Route | What |
| --- | --- |
| `PUT me/push` `{token, platform: android \| ios, app}` | This phone takes a push; `app` is its code at the Mobile Apps portal |
| `DELETE me/push` | It takes none any more |
| `GET /api/o/{org}/customers/people/{id}/phones` | Owners and admins: `{items: [{token, platform, app, at}]}`, where the customer is signed in now |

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

The `customers_*` tools in `server/src/tools.rs` and `server/src/reviews/desk.rs` do what the API does, with the same rights, plus the engine's record tools.

## Tests

`cargo test -p portal-customers` (needs MongoDB: `TEST_MONGODB_URI`); `node scripts/coverage.mjs customers` from
`core/platform` (web pages, 100 %).
